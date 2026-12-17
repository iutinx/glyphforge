//! The scene pass: the world drawn into the G-buffer.
//!
//! The pass draws the tile layers of the extract into the four targets
//! of the G-buffer in one go (docs/architecture.md 8.1, 8.3): a tile is
//! a parallelogram on the screen — the projection of its ground square —
//! and every pixel of it takes the colour, the normal, the depth and the
//! material of the tile.
//!
//! The work is shared this way: the **extract** hands the layers over,
//! whole; the **CPU side** of this pass projects every tile of them with
//! the camera of the extract, leaves the ones that are off the picture
//! out, and packs what is left into instances; the **GPU side** expands
//! each instance into its two triangles and writes the four targets. The
//! order of the drawing is the painter's one: the far tiles are drawn
//! first, and what they hold on the screen the near ones overwrite, so
//! no depth buffer is needed (docs/architecture.md 8.3).
//!
//! A tile of a layer is one unit of the world wide and deep. The tile at
//! `x` and `y` of a layer stands `x` units to the right and `y` units
//! ahead of where the layer stands, and as high above the ground as the
//! layer is, plus what the tileset says about the tile itself. Tile zero
//! draws nothing.
//!
//! The instances are 44 bytes, and the shader mirrors the layout the
//! Rust side defines. The offsets are checked by the tests, the way the
//! layer uniforms are (docs/architecture.md 8.4).

use std::num::NonZeroU64;

use gf_core::fixed::{SUB, Vec2Fx};
use gf_core::glam::UVec2;
use gf_gpu::{FrameTimer, GpuContext, Inputs, PipelineCache, ShaderLibrary};
use gf_world::projection::{Projection25, ScreenBox};
use wgpu::{
    BindGroup, BindGroupLayout, BindingType, Buffer, BufferBindingType, BufferUsages, Color,
    ColorTargetState, Device, FragmentState, LoadOp, MultisampleState, PipelineCompilationOptions,
    PrimitiveState, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline,
    RenderPipelineDescriptor, SamplerBindingType, ShaderModuleDescriptor, ShaderStages, StoreOp,
    TextureViewDimension, VertexBufferLayout, VertexFormat, VertexState, VertexStepMode,
};

use crate::error::RenderError;
use crate::extract::{
    ExtractedCamera, ExtractedPaintedLayer, ExtractedSprite, ExtractedTileLayer,
    ExtractedWaterBody, RenderWorld, the_picture,
};
use crate::gbuffer::GBuffer;
use crate::sheet::{SheetAsset, SheetTexture, Sheets};
use crate::texture_set::TextureSetTexture;
use crate::texture_set::{TextureSetAsset, TextureSets};
use crate::tileset::{TileDef, Tilesets};

/// The name the scene shader is known by.
pub const SCENE_SHADER_NAME: &str = "scene";

/// The body of the pass.
const PASS_BODY: &str = include_str!("shaders/scene.wgsl");

/// The size of one instance, in bytes.
pub const INSTANCE_SIZE: u64 = 68;

/// Where the fields of an instance are, in bytes.
const ORIGIN_OFFSET: u64 = 0;
const EDGE_X_OFFSET: u64 = 8;
const EDGE_Y_OFFSET: u64 = 16;
const DEPTH_OFFSET: u64 = 24;
const DEPTH_V_OFFSET: u64 = 28;
const KIND_OFFSET: u64 = 32;
const ALBEDO_OFFSET: u64 = 36;
const NORMAL_OFFSET: u64 = 40;
const MATERIAL_OFFSET: u64 = 44;
const FRAME_AT_OFFSET: u64 = 48;
const FRAME_SIZE_OFFSET: u64 = 52;
const DEPTH_SCALE_OFFSET: u64 = 56;
const LAYER_OFFSET: u64 = 60;

/// One thing of the picture, as the GPU draws it: a tile or a sprite.
///
/// The quad is a parallelogram: where it starts, and the two edges of it,
/// in the space of the projection — the camera's own ground point is the
/// origin, and the world ahead of it is up the screen, which is the
/// negative y of the projection (docs/architecture.md 7.1). How a point
/// of that space lands in the picture is the shader's business, from the
/// size of the picture in the uniforms. The depth is the one of the
/// starting corner, and `depth_v` is how much deeper the far edge of it
/// is, which the GPU interpolates over the quad.
///
/// A **tile** (kind zero) lies on the ground: its two edges are the right
/// and the forward edge of its ground square, and it takes its colour,
/// normal and material from the tileset. A **sprite** (kind one) stands
/// up: its two edges are the right and the up edge, and it takes its
/// colour from a frame of a sheet, its normal and material from the
/// sheet, and the frame is named by where it is and how big it is in the
/// image. The two kinds are in one list, sorted far-first together,
/// because the painter's order is the only depth there is and a sprite
/// in front of a raised tile has to be drawn after it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TileInstance {
    /// Where the near corner of the quad lands, in the projection.
    pub origin: [f32; 2],
    /// Where the quad's right edge goes.
    pub edge_x: [f32; 2],
    /// Where the quad's forward edge goes (a tile) or its up edge (a
    /// sprite).
    pub edge_y: [f32; 2],
    /// How far away the near corner is.
    pub depth: f32,
    /// How much deeper the far edge is.
    pub depth_v: f32,
    /// Which kind the instance is: zero a tile, one a sprite.
    pub kind: u32,
    /// The colour of the surface, packed sRGB (a tile).
    pub albedo: u32,
    /// The normal of the surface, encoded.
    pub normal: u32,
    /// Which material the surface is.
    pub material: u32,
    /// Where the frame is in the image of the sheet, in pixels from the
    /// top left (a sprite).
    pub frame_at: [u16; 2],
    /// How big the frame is, in pixels (a sprite).
    pub frame_size: [u16; 2],
    /// How much a unit of the depth map moves the depth of a pixel, in
    /// sub-units (a painted layer). The maps of a painted layer are the
    /// layers of the textures of its set, and the depth of a pixel is the
    /// depth of the plane of the layer plus what this says of the byte of
    /// the depth map.
    ///
    /// It is before `layer` so that the struct has no padding of its own:
    /// a `Pod` type may not have any, and the bytes of an instance are
    /// uploaded as they are.
    pub depth_scale: f32,
    /// Which layer of the sheet texture the sprite's sheet is, or of the
    /// textures of a painted layer.
    pub layer: u16,
    /// Padding, so that the instance is a whole number of sixteen bytes.
    pub padding: [u16; 3],
}

/// The uniforms of the pass: how big the picture is.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SceneUniforms {
    /// The size of the picture, in pixels.
    pub size: [f32; 2],
    /// Padding, so that the struct is a whole number of sixteen bytes.
    pub padding: [f32; 2],
}

impl SceneUniforms {
    /// The uniforms of a picture.
    #[must_use]
    pub fn new(size: UVec2) -> Self {
        Self {
            size: [as_f32(i64::from(size.x)), as_f32(i64::from(size.y))],
            padding: [0.0; 2],
        }
    }
}

/// The picture of one frame, as the scene pass draws it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneFrame {
    /// The tiles, far ones first.
    pub instances: Vec<TileInstance>,
    /// The water of the frame: the mask the water pass samples, or `None`
    /// when there is no body of water to shade.
    pub water: Option<WaterRegion>,
}

/// The water of one frame, as the mask the water pass samples.
///
/// The water is a post pass over the G-buffer, so it has to know which
/// pixels are over the water. That is not a shape the G-buffer says: the
/// pixels of a fish over the lake are a fish, not a lake. The mask is the
/// answer — one texel per tile of the layer the body sits on, and the red
/// channel says whether the tile is the water the body names
/// (ADR 0009, D5; docs/architecture.md 8.4.2).
///
/// The pass samples it at the place of the surface the pixel shows, which
/// is on the ground: the mask is a map of the ground, not of the screen.
///
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WaterRegion {
    /// Where the tile `(0, 0)` of the mask stands, in units. A tile is one
    /// unit of the world, so the texel of a place is the place minus this.
    pub origin: Vec2Fx,
    /// How many tiles the mask is wide.
    pub columns: u32,
    /// How many tiles the mask is deep.
    pub rows: u32,
    /// The mask, one byte a tile, in rows: 255 is water, zero is not.
    pub mask: Vec<u8>,
}

impl WaterRegion {
    /// The texel of a place on the ground, or `None` when the place is
    /// outside the mask.
    #[must_use]
    pub fn texel(&self, place: Vec2Fx) -> Option<usize> {
        let x = place.x.checked_sub(self.origin.x)?;
        let y = place.y.checked_sub(self.origin.y)?;
        if x < 0 || y < 0 {
            return None;
        }
        let x = usize::try_from(x).ok()?;
        let y = usize::try_from(y).ok()?;
        let columns = usize::try_from(self.columns).ok()?;
        let rows = usize::try_from(self.rows).ok()?;
        let wide = columns.checked_mul(SUB as usize)?;
        let deep = rows.checked_mul(SUB as usize)?;
        if x >= wide || y >= deep {
            return None;
        }
        Some((y / SUB as usize) * columns + (x / SUB as usize))
    }

    /// Whether the tile of a place on the ground is water.
    #[must_use]
    pub fn is_water(&self, place: Vec2Fx) -> bool {
        self.texel(place)
            .and_then(|index| self.mask.get(index).copied())
            .unwrap_or(0)
            > 127
    }
}

/// Builds the picture from the extract, for the scene pass to draw.
///
/// The viewport is how many pixels the picture is, when there is one:
/// the tiles that are off it are left out. A tile whose tileset is not
/// loaded, or whose tile the tileset does not have, is left out too, and
/// the store says so once, not every frame.
///
/// The instances are in the space of the projection, where the camera's
/// own ground point is the origin: how they land in the picture is the
/// shader's business, from the size of it in the uniforms.
#[must_use]
pub fn build_scene(
    render: &RenderWorld,
    viewport: Option<(u32, u32)>,
    tilesets: &mut Tilesets,
    sheets: &mut Sheets,
    texture: Option<&SheetTexture>,
    texture_sets: &mut TextureSets,
) -> SceneFrame {
    let camera = render.camera.unwrap_or_default();
    let projection = camera.projection;
    let picture = viewport
        .map(|(width, height)| the_picture(as_f32(i64::from(width)), as_f32(i64::from(height))));

    let mut instances: Vec<TileInstance> = Vec::new();
    // The things that are not there are said once, after the work: the
    // store is borrowed while the tiles are read, and the warnings are
    // the store's to give.
    let mut missing: Vec<gf_assets::AssetId> = Vec::new();
    let mut unknown: Vec<(gf_assets::AssetId, u32)> = Vec::new();
    for layer in &render.tile_layers {
        let Some(tileset) = tilesets.get(layer.tileset) else {
            missing.push(layer.tileset);
            continue;
        };
        let columns = usize::try_from(layer.columns).unwrap_or(0);
        if columns == 0 {
            continue;
        }
        let rows = layer.rows();

        for y in 0..rows {
            for x in 0..columns {
                let Some(id) =
                    layer.tile_at(u32::try_from(x).unwrap_or(0), u32::try_from(y).unwrap_or(0))
                else {
                    continue;
                };
                if id == 0 {
                    continue;
                }
                let Some(def) = tileset.tile(id) else {
                    unknown.push((layer.tileset, id));
                    continue;
                };
                if let Some(picture) = &picture {
                    let near = place(layer, x, y);
                    let height = height_of(layer, def);
                    let reached = projection.screen_box_at(
                        near,
                        height,
                        corner_ahead_of(near),
                        height,
                        camera.position,
                        camera.height,
                        camera.zoom,
                    );
                    if !reached.overlaps(picture) {
                        continue;
                    }
                }
                instances.push(instance_of(&camera, layer, x, y, def));
            }
        }
    }

    // The painted layers, in the order of the extract, which is
    // far-ones-first: a picture with a depth of its own stands among the
    // tiles and the sprites by the depth of where it stands.
    instances.extend(painted_instances(
        &camera,
        picture.as_ref(),
        &render.painted_layers,
        texture_sets,
    ));

    // The sprites, in the order of the extract, which is far-ones-first
    // with the ties by identity. The sort below puts them among the
    // tiles, so the order they are built in only decides the ties.
    let mut sprites: Vec<gf_assets::AssetId> = Vec::new();
    for sprite in &render.sprites {
        let Some(sheet) = sheets.get(sprite.sheet) else {
            sprites.push(sprite.sheet);
            continue;
        };
        let Some(layer) = sheets.layer(sprite.sheet) else {
            sprites.push(sprite.sheet);
            continue;
        };
        // A sheet that is not one of the layers of the texture yet is not
        // drawn: the texture is built when the sheets change, and a
        // sprite of a sheet that came after it would have no layer.
        if texture.is_none_or(|texture| layer >= texture.layers()) {
            sprites.push(sprite.sheet);
            continue;
        }
        if let Some(instance) = sprite_instance(&camera, sprite, sheet, layer) {
            instances.push(instance);
        }
    }

    // The far ones are drawn first, so that the near ones overwrite
    // them. Tiles and sprites are in one list, sorted together: a sprite
    // that stands in front of a raised tile has to be drawn after it,
    // and the painter's order is the only depth there is. Ties keep the
    // order they were built in — the layers in the order of their
    // identities, the tiles of a layer row by row, the sprites far-first
    // — which is the same on every machine. A stable sort keeps it that
    // way.
    instances.sort_by(|one, other| other.depth.total_cmp(&one.depth));

    for id in missing {
        tilesets.warn_missing(id);
    }
    for (id, tile) in unknown {
        tilesets.warn_tile(id, tile);
    }
    for id in sprites {
        sheets.warn_missing(id);
    }

    SceneFrame {
        instances,
        water: water_region(render, tilesets),
    }
}

/// The water of the frame: the mask of the first body of water, as the
/// pass samples it.
///
/// The mask is built on the tile grid of the first layer, in the order of
/// the identities, whose tiles reach into the region of the body. A tile
/// is water when its tileset says it is the material the body names; a
/// body that names no material is water over the whole of the layer it
/// sits on. A scene of more than one body of water shades the first one
/// and the pipeline says so once, the way the lights do.
fn water_region(render: &RenderWorld, tilesets: &Tilesets) -> Option<WaterRegion> {
    let body = render.water.first()?;
    let wanted = body.tile_material;
    let layer = render
        .tile_layers
        .iter()
        .find(|layer| layer_reaches(layer, body))?;
    let columns = layer.columns;
    let rows = u32::try_from(layer.rows()).unwrap_or(0);
    if columns == 0 || rows == 0 {
        return None;
    }

    let mut mask = vec![0_u8; (columns as usize) * (rows as usize)];
    for y in 0..rows {
        for x in 0..columns {
            let corner = place(layer, x as usize, y as usize);
            let water = match wanted {
                None => true,
                Some(wanted) => render.tile_layers.iter().any(|other| {
                    tile_at_world(other, corner)
                        .and_then(|tile| tilesets.get(other.tileset)?.tile(tile))
                        .is_some_and(|def| u32::from(def.material) == wanted)
                }),
            };
            if water {
                mask[(y as usize) * (columns as usize) + x as usize] = 255;
            }
        }
    }

    Some(WaterRegion {
        origin: layer.position,
        columns,
        rows,
        mask,
    })
}

/// Whether the tiles of a layer reach into the region of a body of water.
fn layer_reaches(layer: &ExtractedTileLayer, body: &ExtractedWaterBody) -> bool {
    let near_x = i64::from(layer.position.x);
    let near_y = i64::from(layer.position.y);
    let far_x = near_x.saturating_add(i64::from(layer.columns) * i64::from(SUB));
    let far_y = near_y.saturating_add(i64::try_from(layer.rows()).unwrap_or(0) * i64::from(SUB));
    let body_near_x = i64::from(body.position.x);
    let body_near_y = i64::from(body.position.y);
    let body_far_x = body_near_x.saturating_add(i64::from(body.size.x));
    let body_far_y = body_near_y.saturating_add(i64::from(body.size.y));
    near_x < body_far_x && far_x > body_near_x && near_y < body_far_y && far_y > body_near_y
}

/// The tile of a layer at a place on the ground, when the place is a tile
/// corner of it.
///
/// The layers of a scene stand on the same grid of whole units, which is
/// what a tile is; a layer that is off the grid by a fraction of a unit
/// contributes nothing rather than a tile it does not have.
fn tile_at_world(layer: &ExtractedTileLayer, place: Vec2Fx) -> Option<u32> {
    let x = place.x.checked_sub(layer.position.x)?;
    let y = place.y.checked_sub(layer.position.y)?;
    if x < 0 || y < 0 || x % SUB != 0 || y % SUB != 0 {
        return None;
    }
    layer.tile_at(u32::try_from(x / SUB).ok()?, u32::try_from(y / SUB).ok()?)
}

/// The projection the camera draws with.
fn projection_of(camera: &ExtractedCamera) -> Projection25 {
    camera.projection
}

/// Where the tile at `x` and `y` of a layer stands, on the ground.
fn place(layer: &ExtractedTileLayer, x: usize, y: usize) -> Vec2Fx {
    Vec2Fx::new(stepped(layer.position.x, x), stepped(layer.position.y, y))
}

/// A position that is `steps` whole units along an axis.
fn stepped(base: i32, steps: usize) -> i32 {
    let moved = i64::from(base) + i64::try_from(steps).unwrap_or(0) * i64::from(SUB);
    i32::try_from(moved).unwrap_or(if moved > 0 { i32::MAX } else { i32::MIN })
}

/// The far corner of a tile's ground square, from its near corner.
fn corner_ahead_of(near: Vec2Fx) -> Vec2Fx {
    Vec2Fx::new(near.x.saturating_add(SUB), near.y.saturating_add(SUB))
}

/// How high a tile sits: where its layer is, plus what it says itself.
fn height_of(layer: &ExtractedTileLayer, def: &TileDef) -> i32 {
    layer.height.saturating_add(def.height)
}

/// The instance of one tile.
///
/// The quad is in the space of the projection: the near corner is where
/// the tile's near ground corner lands, and the two edges are where its
/// right edge and its forward edge go, from that corner. How the corner
/// lands in the picture is the shader's business.
fn instance_of(
    camera: &ExtractedCamera,
    layer: &ExtractedTileLayer,
    x: usize,
    y: usize,
    def: &TileDef,
) -> TileInstance {
    let projection = projection_of(camera);
    let near = place(layer, x, y);
    let right = Vec2Fx::new(near.x.saturating_add(SUB), near.y);
    let ahead = Vec2Fx::new(near.x, near.y.saturating_add(SUB));
    let height = height_of(layer, def);

    let p0 = projection.project_at(near, height, camera.position, camera.height, camera.zoom);
    let p1 = projection.project_at(right, height, camera.position, camera.height, camera.zoom);
    let p2 = projection.project_at(ahead, height, camera.position, camera.height, camera.zoom);

    TileInstance {
        origin: [p0.x, p0.y],
        edge_x: [p1.x - p0.x, p1.y - p0.y],
        edge_y: [p2.x - p0.x, p2.y - p0.y],
        depth: p0.depth,
        depth_v: p2.depth - p0.depth,
        kind: 0,
        albedo: def.albedo.pack(),
        normal: def.normal.encode(),
        material: u32::from(def.material),
        frame_at: [0; 2],
        frame_size: [0; 2],
        depth_scale: 0.0,
        layer: 0,
        padding: [0; 3],
    }
}

/// The instance of one sprite.
///
/// The sprite stands up in the world: the near corner is where it
/// stands, the right edge is its width along x, and the up edge is its
/// height above the ground. Its colour comes from the frame of the sheet
/// it names, and its normal and material from the sheet. `None` when the
/// sheet has no such frame, or the frame is too large for the instance,
/// or the sheet is not one of the layers of the texture.
fn sprite_instance(
    camera: &ExtractedCamera,
    sprite: &ExtractedSprite,
    sheet: &SheetAsset,
    layer: u32,
) -> Option<TileInstance> {
    let projection = projection_of(camera);
    let at = sheet.frame_at(sprite.frame)?;
    let frame = sheet.file.frame;
    let frame_at = [u16::try_from(at.x).ok()?, u16::try_from(at.y).ok()?];
    let frame_size = [u16::try_from(frame.x).ok()?, u16::try_from(frame.y).ok()?];
    let layer = u16::try_from(layer).ok()?;

    let base = projection.project_at(
        sprite.position,
        sprite.height,
        camera.position,
        camera.height,
        camera.zoom,
    );
    let right = Vec2Fx::new(
        sprite.position.x.saturating_add(sprite.size.x),
        sprite.position.y,
    );
    let top = projection.project_at(
        sprite.position,
        sprite.height.saturating_add(sprite.size.y),
        camera.position,
        camera.height,
        camera.zoom,
    );
    let side = projection.project_at(
        right,
        sprite.height,
        camera.position,
        camera.height,
        camera.zoom,
    );

    Some(TileInstance {
        origin: [base.x, base.y],
        edge_x: [side.x - base.x, side.y - base.y],
        edge_y: [top.x - base.x, top.y - base.y],
        depth: base.depth,
        depth_v: top.depth - base.depth,
        kind: 1,
        albedo: 0,
        normal: sheet.file.normal.encode(),
        material: u32::from(sheet.file.material),
        frame_at,
        frame_size,
        depth_scale: 0.0,
        layer,
        padding: [0; 3],
    })
}

/// The instances of the painted layers of the extract.
///
/// The picture of a texture set is one instance of kind two, far ones
/// first among themselves; a layer whose set is not loaded is not drawn,
/// and the store says so once.
fn painted_instances(
    camera: &ExtractedCamera,
    picture: Option<&ScreenBox>,
    layers: &[ExtractedPaintedLayer],
    sets: &mut TextureSets,
) -> Vec<TileInstance> {
    let projection = projection_of(camera);
    let mut instances = Vec::new();
    for layer in layers {
        let Some(set) = sets.get(layer.texture_set) else {
            sets.warn_missing(layer.texture_set);
            continue;
        };
        let Some(map_layer) = sets.layer(layer.texture_set) else {
            sets.warn_missing(layer.texture_set);
            continue;
        };
        let map_layer = u16::try_from(map_layer).unwrap_or(u16::MAX);
        let instance = painted_instance(camera, layer, set, map_layer);
        if let Some(picture) = picture {
            let reached = projection.screen_box_at(
                layer.position,
                layer.height,
                Vec2Fx::new(
                    layer.position.x.saturating_add(layer.size.x),
                    layer.position.y,
                ),
                layer.height.saturating_add(layer.size.y),
                camera.position,
                camera.height,
                camera.zoom,
            );
            if !reached.overlaps(picture) {
                continue;
            }
        }
        instances.push(instance);
    }
    instances
}

/// The instance of one painted layer.
///
/// The picture stands up in the world the way a sprite does: the near
/// corner is where it stands, the right edge is its width along x, and
/// the up edge is its height above the ground. The colour, the way it
/// faces, the depth of every pixel and the material come from the maps of
/// the texture set, and the maps are the layer of the textures that
/// `layer` names. The frame of the maps is the size of the set: a set
/// that is smaller than the textures of the sets sits in the top left of
/// its layer.
fn painted_instance(
    camera: &ExtractedCamera,
    layer: &ExtractedPaintedLayer,
    set: &TextureSetAsset,
    map_layer: u16,
) -> TileInstance {
    let size = set.size;
    let projection = projection_of(camera);
    let base = projection.project_at(
        layer.position,
        layer.height,
        camera.position,
        camera.height,
        camera.zoom,
    );
    let right = Vec2Fx::new(
        layer.position.x.saturating_add(layer.size.x),
        layer.position.y,
    );
    let top = projection.project_at(
        layer.position,
        layer.height.saturating_add(layer.size.y),
        camera.position,
        camera.height,
        camera.zoom,
    );
    let right_at = projection.project_at(
        right,
        layer.height,
        camera.position,
        camera.height,
        camera.zoom,
    );

    TileInstance {
        origin: [base.x, base.y],
        edge_x: [right_at.x - base.x, right_at.y - base.y],
        edge_y: [top.x - base.x, top.y - base.y],
        depth: base.depth,
        depth_v: top.depth - base.depth,
        kind: 2,
        albedo: 0,
        normal: 0,
        material: 0,
        frame_at: [0, 0],
        frame_size: [
            u16::try_from(size.x).unwrap_or(u16::MAX),
            u16::try_from(size.y).unwrap_or(u16::MAX),
        ],
        // The depth of an instance is in units of the world, and the
        // scale of the map is said in sub-units: the one is the other
        // over `SUB`.
        depth_scale: as_f32(i64::from(set.file.depth_scale)) / as_f32(i64::from(SUB)),
        layer: map_layer,
        padding: [0; 3],
    }
}

/// The source of the scene shader.
#[must_use]
pub fn shader_source() -> &'static str {
    PASS_BODY
}

/// The key a pipeline is cached under: the four formats it writes into.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SceneKey {
    albedo: String,
    normal: String,
    depth: String,
    material: String,
    shadow: String,
}

/// The pass that draws the tiles and the sprites of the world into the
/// G-buffer.
///
/// The shader is validated when the pass is made, and the pipeline is
/// built the first time it draws and kept for the next time
/// (docs/architecture.md 8.9).
pub struct ScenePass {
    device: Device,
    library: ShaderLibrary,
    cache: PipelineCache<SceneKey, RenderPipeline>,
    layout: BindGroupLayout,
    bind_group: BindGroup,
    uniforms: Buffer,
    instances: Buffer,
    instance_capacity: u64,
    sheet_layout: BindGroupLayout,
    sampler: wgpu::Sampler,
    texture_set_layout: BindGroupLayout,
}

impl ScenePass {
    /// Creates the pass and validates its shader.
    ///
    /// # Errors
    ///
    /// Returns an error when the shader does not validate.
    pub fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let mut library = ShaderLibrary::new();
        library
            .update(SCENE_SHADER_NAME, PASS_BODY, context.shader_caps())
            .map_err(|error| RenderError::Shader {
                name: error.name().to_owned(),
                message: error.message().to_owned(),
            })?;

        let device = context.device().clone();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(SCENE_SHADER_NAME),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(16),
                },
                count: None,
            }],
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene uniforms"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(SCENE_SHADER_NAME),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let instances = Self::empty_instances(&device);
        let texture_set_layout = texture_set_layout(&device);
        let sheet_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene sheets"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::NonFiltering),
                    count: None,
                },
            ],
        });
        // The coverage of a glyph is a picture and it must not be
        // smoothed; the picture of a sprite is the same.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene sheets"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        Ok(Self {
            device,
            library,
            cache: PipelineCache::new(),
            layout,
            bind_group,
            uniforms,
            instances,
            sheet_layout,
            sampler,
            texture_set_layout,
            instance_capacity: 0,
        })
    }

    /// The bind group of the sheets: the array texture and its sampler.
    fn sheet_group(
        device: &Device,
        layout: &BindGroupLayout,
        sampler: &wgpu::Sampler,
        sheets: &SheetTexture,
    ) -> BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene sheets"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(sheets.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    /// The bind group of the maps of the painted layers.
    fn texture_set_group(
        device: &Device,
        layout: &BindGroupLayout,
        sets: &TextureSetTexture,
    ) -> BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene texture sets"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(sets.albedo_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(sets.normal_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(sets.depth_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(sets.material_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(sets.emissive_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(sets.shadow_view()),
                },
            ],
        })
    }

    /// A buffer to hold instances in, before the first one is uploaded.
    fn empty_instances(device: &Device) -> Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene instances"),
            size: INSTANCE_SIZE,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// The pipeline for the formats of a G-buffer, built when needed.
    ///
    /// The parts of the pass the pipeline is built from are handed over
    /// one by one, so that the draw that asks for it can use the other
    /// parts of the pass while the pipeline is out of the cache.
    ///
    /// # Errors
    ///
    /// Returns an error when the shader is missing or the pipeline
    /// cannot be built.
    fn pipeline<'p>(
        device: &Device,
        library: &ShaderLibrary,
        layout: &BindGroupLayout,
        sheet_layout: &BindGroupLayout,
        texture_set_layout: &BindGroupLayout,
        cache: &'p mut PipelineCache<SceneKey, RenderPipeline>,
    ) -> Result<&'p RenderPipeline, RenderError> {
        let source = library
            .get(SCENE_SHADER_NAME)
            .ok_or_else(|| RenderError::MissingShader {
                name: SCENE_SHADER_NAME.to_owned(),
            })?
            .source();

        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some(SCENE_SHADER_NAME),
            source,
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(SCENE_SHADER_NAME),
            bind_group_layouts: &[Some(layout), Some(sheet_layout), Some(texture_set_layout)],
            immediate_size: 0,
        });

        let key = SceneKey {
            albedo: format!("{:?}", crate::gbuffer::ALBEDO_FORMAT),
            normal: format!("{:?}", crate::gbuffer::NORMAL_FORMAT),
            depth: format!("{:?}", crate::gbuffer::DEPTH_FORMAT),
            material: format!("{:?}", crate::gbuffer::MATERIAL_FORMAT),
            shadow: format!("{:?}", crate::gbuffer::SHADOW_FORMAT),
        };
        let inputs = Inputs::empty()
            .with_bytes(PASS_BODY.as_bytes())
            .with_bytes(key.albedo.as_bytes())
            .with_bytes(key.normal.as_bytes())
            .with_bytes(key.depth.as_bytes())
            .with_bytes(key.material.as_bytes())
            .with_bytes(key.shadow.as_bytes());

        cache
            .get_or_build(key, inputs, || -> Result<RenderPipeline, RenderError> {
                Ok(device.create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some(SCENE_SHADER_NAME),
                    layout: Some(&pipeline_layout),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some("vs_main"),
                        compilation_options: PipelineCompilationOptions::default(),
                        buffers: &[Some(instance_layout())],
                    },
                    fragment: Some(FragmentState {
                        module: &module,
                        entry_point: Some("fs_main"),
                        compilation_options: PipelineCompilationOptions::default(),
                        targets: &gbuffer_targets(),
                    }),
                    primitive: PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                }))
            })
            .map_err(|failure| RenderError::Pipeline {
                message: failure.error.clone(),
            })
    }

    /// Draws the picture into the G-buffer, and submits the work.
    ///
    /// The four targets are cleared first, so that what a frame before
    /// drew does not show through where this frame draws nothing.
    ///
    /// # Errors
    ///
    /// Returns an error when the pipeline cannot be built.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        context: &GpuContext,
        gbuffer: &GBuffer,
        frame: &SceneFrame,
        sheets: &SheetTexture,
        texture_sets: &TextureSetTexture,
        timer: Option<&FrameTimer>,
        part: u32,
    ) -> Result<(), RenderError> {
        let pipeline = Self::pipeline(
            &self.device,
            &self.library,
            &self.layout,
            &self.sheet_layout,
            &self.texture_set_layout,
            &mut self.cache,
        )?;

        let uniforms = SceneUniforms::new(gbuffer.size());
        context
            .queue()
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));

        let bytes = bytemuck::cast_slice(frame.instances.as_slice());
        Self::upload_instances(
            &self.device,
            &mut self.instances,
            &mut self.instance_capacity,
            context.queue(),
            bytes,
        );

        let sheet_group =
            Self::sheet_group(&self.device, &self.sheet_layout, &self.sampler, sheets);
        let texture_set_group =
            Self::texture_set_group(&self.device, &self.texture_set_layout, texture_sets);

        let count = u32::try_from(frame.instances.len()).unwrap_or(u32::MAX);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(SCENE_SHADER_NAME),
            });
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some(SCENE_SHADER_NAME),
                color_attachments: &gbuffer_attachments(gbuffer),
                depth_stencil_attachment: None,
                timestamp_writes: timer.and_then(|timer| timer.writes(part)),
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_bind_group(1, &sheet_group, &[]);
            pass.set_bind_group(2, &texture_set_group, &[]);
            if !frame.instances.is_empty() {
                pass.set_vertex_buffer(0, self.instances.slice(..));
                // Two triangles of a quad: six vertices an instance.
                pass.draw(0..6, 0..count);
            }
        }

        context.queue().submit([encoder.finish()]);
        Ok(())
    }

    /// Makes room for the instances of a frame, and uploads them.
    ///
    /// The buffer grows and is not shrunk: a scene does not get smaller
    /// for long.
    fn upload_instances(
        device: &Device,
        instances: &mut Buffer,
        capacity: &mut u64,
        queue: &wgpu::Queue,
        bytes: &[u8],
    ) {
        let wanted = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if wanted > *capacity {
            let wanted_capacity = wanted.max(4096);
            *instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("scene instances"),
                size: wanted_capacity,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            *capacity = wanted_capacity;
        }
        if !bytes.is_empty() {
            queue.write_buffer(instances, 0, bytes);
        }
    }
}

/// A whole number, as the float of the picture.
fn as_f32(value: i64) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    {
        value as f32
    }
}

/// The layout of the bind group of the maps of the painted layers.
///
/// Five 2D array textures, one layer a texture set: the colour, the normal
/// and the glow are colours; the depth is a float a pixel and the material
/// is a number, and neither of those is filtered (docs/architecture.md
/// 8.3).
fn texture_set_layout(device: &Device) -> BindGroupLayout {
    let color = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("scene texture sets"),
        entries: &[
            color(0),
            color(1),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            color(4),
            color(5),
        ],
    })
}

/// The layout of the instances, as the vertex stage reads them.
fn instance_layout() -> VertexBufferLayout<'static> {
    VertexBufferLayout {
        array_stride: INSTANCE_SIZE,
        step_mode: VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute {
                format: VertexFormat::Float32x2,
                offset: ORIGIN_OFFSET,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Float32x2,
                offset: EDGE_X_OFFSET,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Float32x2,
                offset: EDGE_Y_OFFSET,
                shader_location: 2,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Float32,
                offset: DEPTH_OFFSET,
                shader_location: 3,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Float32,
                offset: DEPTH_V_OFFSET,
                shader_location: 4,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Uint32,
                offset: ALBEDO_OFFSET,
                shader_location: 5,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Uint32,
                offset: NORMAL_OFFSET,
                shader_location: 6,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Uint32,
                offset: MATERIAL_OFFSET,
                shader_location: 7,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Uint32,
                offset: KIND_OFFSET,
                shader_location: 8,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Uint16,
                offset: FRAME_AT_OFFSET,
                shader_location: 9,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Uint16x2,
                offset: FRAME_SIZE_OFFSET,
                shader_location: 10,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Float32,
                offset: DEPTH_SCALE_OFFSET,
                shader_location: 11,
            },
            wgpu::VertexAttribute {
                format: VertexFormat::Uint16,
                offset: LAYER_OFFSET,
                shader_location: 12,
            },
        ],
    }
}

fn gbuffer_attachments(gbuffer: &GBuffer) -> [Option<RenderPassColorAttachment<'_>>; 6] {
    let clear = |target, load| {
        Some(RenderPassColorAttachment {
            view: gbuffer.view(target),
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: StoreOp::Store,
            },
        })
    };
    let zero = Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };
    [
        clear(
            crate::gbuffer::GBufferTarget::Albedo,
            LoadOp::Clear(Color::TRANSPARENT),
        ),
        clear(
            crate::gbuffer::GBufferTarget::Normal,
            LoadOp::Clear(Color {
                r: 0.5,
                g: 0.5,
                b: 1.0,
                a: 0.0,
            }),
        ),
        clear(crate::gbuffer::GBufferTarget::Depth, LoadOp::Clear(zero)),
        clear(crate::gbuffer::GBufferTarget::Material, LoadOp::Clear(zero)),
        clear(
            crate::gbuffer::GBufferTarget::Emissive,
            LoadOp::Clear(Color::TRANSPARENT),
        ),
        clear(
            crate::gbuffer::GBufferTarget::Shadow,
            LoadOp::Clear(Color::WHITE),
        ),
    ]
}

/// The five targets of the G-buffer, as the fragment stage writes them.
fn gbuffer_targets() -> [Option<ColorTargetState>; 6] {
    [
        Some(ColorTargetState {
            format: crate::gbuffer::ALBEDO_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(ColorTargetState {
            format: crate::gbuffer::NORMAL_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(ColorTargetState {
            format: crate::gbuffer::DEPTH_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(ColorTargetState {
            format: crate::gbuffer::MATERIAL_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(ColorTargetState {
            format: crate::gbuffer::EMISSIVE_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(ColorTargetState {
            format: crate::gbuffer::SHADOW_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::texture_set::{TextureSetAsset, TextureSetFile, TextureSetMaps};

    use gf_assets::AssetId;
    use gf_cellgrid::color::Rgba8;
    use gf_core::ids::SimId;
    use gf_world::projection::Projection25;

    use crate::extract::{ExtractedSprite, ExtractedTileLayer, RenderWorld};
    use crate::sheet::{SheetAsset, SheetFile};
    use crate::tileset::{TileDef, TilesetAsset, TilesetFile};

    /// A camera at the origin, on the ground, not zoomed, with the
    /// oblique projection.
    fn camera() -> ExtractedCamera {
        ExtractedCamera {
            position: Vec2Fx::ZERO,
            height: 0,
            zoom: 1.0,
            projection: Projection25::oblique(),
        }
    }

    /// A camera that stands where the position says.
    fn camera_at(x: i32, y: i32, zoom: f32) -> ExtractedCamera {
        ExtractedCamera {
            position: Vec2Fx::new(x, y),
            height: 0,
            zoom,
            projection: Projection25::oblique(),
        }
    }

    /// A tile of a colour, on the ground, of no material.
    fn tile(albedo: Rgba8) -> TileDef {
        TileDef {
            albedo,
            ..TileDef::default()
        }
    }

    /// A store with one tileset in it, of three tiles: green, grey and
    /// one raised a unit; and the identity the tileset is under.
    fn store() -> (Tilesets, AssetId) {
        let id = AssetId::new();
        let mut store = Tilesets::new();
        store.insert(
            id,
            TilesetAsset {
                file: TilesetFile {
                    version: 1,
                    tiles: vec![
                        tile(Rgba8::BLACK),
                        tile(Rgba8::new(86, 125, 70, 255)),
                        tile(Rgba8::new(120, 120, 128, 255)),
                        TileDef {
                            albedo: Rgba8::new(90, 70, 55, 255),
                            material: 5,
                            height: 256,
                            ..TileDef::default()
                        },
                    ],
                },
            },
        );
        (store, id)
    }

    /// A layer of tiles of ids, at a place and a height.
    fn layer(
        id: u64,
        tileset: AssetId,
        x: i32,
        y: i32,
        height: i32,
        columns: u32,
        tiles: Vec<u32>,
    ) -> ExtractedTileLayer {
        ExtractedTileLayer {
            identity: SimId::new(id),
            position: Vec2Fx::new(x, y),
            tileset,
            tiles,
            columns,
            height,
        }
    }

    /// A store with one sheet of two frames of eight by eight pixels, and
    /// the identity it is under.
    fn sheets() -> (Sheets, AssetId) {
        let id = AssetId::new();
        let mut store = Sheets::new();
        store.insert(
            id,
            SheetAsset {
                columns: 2,
                file: SheetFile {
                    version: 1,
                    image: "sprites.png".to_owned(),
                    frame: UVec2::new(8, 8),
                    frames: 2,
                    material: 4,
                    normal: crate::tileset::SurfaceNormal {
                        x: 0.0,
                        y: -1.0,
                        z: 0.0,
                    },
                },
                width: 16,
                image: vec![0_u8; 16 * 8 * 4],
            },
        );
        (store, id)
    }

    /// A sprite that stands at a place, a unit wide and two tall.
    fn sprite(sheet: AssetId, frame: u32) -> ExtractedSprite {
        ExtractedSprite {
            identity: SimId::new(7),
            position: Vec2Fx::new(256, 0),
            height: 0,
            depth: 0.0,
            sheet,
            frame,
            size: Vec2Fx::new(SUB, 2 * SUB),
        }
    }

    #[test]
    fn a_sprite_becomes_an_instance_that_stands_up() {
        let camera = camera();
        let (store, id) = sheets();
        let sheet = store.get(id).expect("the sheet is there");
        let instance =
            sprite_instance(&camera, &sprite(id, 1), sheet, 0).expect("the sprite is drawn");

        assert_eq!(instance.kind, 1);
        assert_eq!(
            instance.frame_at,
            [8, 0],
            "the second frame is to the right"
        );
        assert_eq!(instance.frame_size, [8, 8]);
        assert_eq!(instance.layer, 0);
        assert_eq!(instance.material, 4, "the material is the sheet's");
        assert_eq!(
            instance.normal,
            crate::tileset::SurfaceNormal {
                x: 0.0,
                y: -1.0,
                z: 0.0
            }
            .encode(),
            "a sprite faces the camera"
        );

        // The sprite stands up: its right edge is along the ground, and
        // its up edge is straight up the screen.
        assert!(instance.edge_x[1].abs() < 1.0e-6, "the right edge is flat");
        assert!(instance.edge_y[0].abs() < 1.0e-6, "the up edge is vertical");
        assert!(instance.edge_y[1] < 0.0, "the up edge goes up the screen");
    }

    #[test]
    fn a_sprite_of_a_frame_the_sheet_does_not_have_is_not_drawn() {
        let camera = camera();
        let (store, id) = sheets();
        let sheet = store.get(id).expect("the sheet is there");
        assert!(sprite_instance(&camera, &sprite(id, 2), sheet, 0).is_none());
    }

    #[test]
    fn an_instance_is_the_size_the_shader_expects() {
        use std::mem::offset_of;

        assert_eq!(
            size_of::<TileInstance>(),
            usize::try_from(INSTANCE_SIZE).unwrap_or(0)
        );
        assert_eq!(INSTANCE_SIZE % 4, 0, "the vertex buffer wants it lined up");
        assert_eq!(offset_of!(TileInstance, origin) as u64, ORIGIN_OFFSET);
        assert_eq!(offset_of!(TileInstance, edge_x) as u64, EDGE_X_OFFSET);
        assert_eq!(offset_of!(TileInstance, edge_y) as u64, EDGE_Y_OFFSET);
        assert_eq!(offset_of!(TileInstance, depth) as u64, DEPTH_OFFSET);
        assert_eq!(offset_of!(TileInstance, depth_v) as u64, DEPTH_V_OFFSET);
        assert_eq!(offset_of!(TileInstance, kind) as u64, KIND_OFFSET);
        assert_eq!(offset_of!(TileInstance, albedo) as u64, ALBEDO_OFFSET);
        assert_eq!(offset_of!(TileInstance, normal) as u64, NORMAL_OFFSET);
        assert_eq!(offset_of!(TileInstance, material) as u64, MATERIAL_OFFSET);
        assert_eq!(offset_of!(TileInstance, frame_at) as u64, FRAME_AT_OFFSET);
        assert_eq!(
            offset_of!(TileInstance, frame_size) as u64,
            FRAME_SIZE_OFFSET
        );
        assert_eq!(offset_of!(TileInstance, layer) as u64, LAYER_OFFSET);
    }

    #[test]
    fn the_source_has_the_bindings_the_layout_expects() {
        let source = shader_source();
        for location in 0..12 {
            assert!(
                source.contains(&format!("@location({location})")),
                "the vertex location {location} is missing"
            );
        }
        assert!(source.contains("fn vs_main"));
        assert!(source.contains("fn fs_main"));
        assert!(
            source.contains("fn srgb_to_linear"),
            "the colour is decoded to linear light before it is written"
        );
        assert!(
            source.contains("texture_2d_array<f32>"),
            "the sheets are one array texture"
        );
        assert!(
            source.contains("discard"),
            "a sprite is cut out: the pixels it does not cover are not drawn"
        );
    }

    #[test]
    fn a_tile_of_the_ground_square_becomes_one_instance() {
        let (mut store, tileset) = store();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 1, vec![1])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert_eq!(frame.instances.len(), 1);
        let instance = frame.instances[0];
        // The oblique projection: a unit to the right is six pixels, a
        // unit ahead is three up the screen, and a unit ahead is a whole
        // one deeper.
        assert_eq!(instance.origin, [0.0, 0.0]);
        assert_eq!(instance.edge_x, [6.0, 0.0]);
        assert!(
            (instance.edge_y[0]).abs() < f32::EPSILON,
            "the forward edge does not lean"
        );
        assert!(
            (instance.edge_y[1] + 3.0).abs() < 1.0e-4,
            "the forward edge is {}",
            instance.edge_y[1]
        );
        assert!((instance.depth).abs() < f32::EPSILON);
        assert!((instance.depth_v - 1.0).abs() < 1.0e-4);
        assert_eq!(instance.albedo, Rgba8::new(86, 125, 70, 255).pack());
        assert_eq!(instance.normal, 0x00FF_8080, "the face-up normal, encoded");
        assert_eq!(instance.material, 0);
    }

    #[test]
    fn a_tile_ahead_is_drawn_up_the_screen_and_further_away() {
        let (mut store, tileset) = store();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 256, 0, 1, vec![2])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        let instance = frame.instances[0];
        // A unit ahead: three pixels up the screen, which is negative y
        // in the space of the projection.
        assert_eq!(instance.origin, [0.0, -3.0]);
        assert!((instance.depth - 1.0).abs() < 1.0e-4);
    }

    #[test]
    fn a_raised_tile_is_a_unit_up_and_deeper() {
        let (mut store, tileset) = store();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 1, vec![3])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        let instance = frame.instances[0];
        // The tileset says the tile is a unit up: six pixels up the
        // screen, and a quarter of a unit deeper.
        assert!(
            (instance.origin[1] + 6.0).abs() < 1.0e-4,
            "the tile is {}",
            instance.origin[1]
        );
        assert!((instance.depth - 0.25).abs() < 1.0e-4);
        assert_eq!(instance.material, 5);
    }

    #[test]
    fn a_tile_of_a_layer_that_is_up_is_up_with_it() {
        let (mut store, tileset) = store();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 256, 1, vec![1])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        let instance = frame.instances[0];
        assert!((instance.origin[1] + 6.0).abs() < 1.0e-4);
        assert!((instance.depth - 0.25).abs() < 1.0e-4);
    }

    /// A store with one texture set of two by two pixels, and the
    /// identity it is under.
    fn texture_sets() -> (TextureSets, AssetId) {
        let id = AssetId::from_path("painted/test.ron");
        let mut store = TextureSets::new();
        store.insert(
            id,
            TextureSetAsset {
                file: TextureSetFile {
                    depth_scale: 128,
                    ..TextureSetFile::default()
                },
                size: UVec2::new(2, 2),
                maps: TextureSetMaps {
                    albedo: [[255_u8, 0, 0, 255]; 4].concat(),
                    normal: [[200_u8, 128, 128, 255]; 4].concat(),
                    depth: vec![128; 4],
                    material: vec![3; 4],
                    emissive: [[10_u8, 20, 30, 255]; 4].concat(),
                    shadow: vec![255; 4],
                },
            },
        );
        (store, id)
    }

    /// A painted layer at a place, of a size.
    fn painted_layer(
        id: u64,
        set: AssetId,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> ExtractedPaintedLayer {
        ExtractedPaintedLayer {
            identity: SimId::new(id),
            position: Vec2Fx::new(x, y),
            height: 0,
            depth: 0.0,
            texture_set: set,
            size: Vec2Fx::new(width, height),
        }
    }

    #[test]
    fn a_painted_layer_is_one_instance_of_its_own_kind() {
        let (mut sets, set) = texture_sets();
        let render = RenderWorld {
            camera: Some(camera_at(0, 0, 1.0)),
            painted_layers: vec![painted_layer(7, set, 0, 0, 512, 256)],
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut Tilesets::new(),
            &mut Sheets::new(),
            None,
            &mut sets,
        );

        assert_eq!(frame.instances.len(), 1, "the picture is one instance");
        let instance = frame.instances[0];
        assert_eq!(instance.kind, 2, "a painted layer is kind two");
        assert_eq!(instance.layer, 0, "the one set is the first layer");
        assert_eq!(instance.frame_size, [2, 2], "the maps are two by two");
        // The maps of a painted layer are its own: the colour, the normal
        // and the material come from the textures, not from the instance.
        assert_eq!(instance.albedo, 0);
        assert_eq!(instance.normal, 0);
        assert_eq!(instance.material, 0);
        assert!(
            (instance.depth_scale - 0.5).abs() < 1.0e-4,
            "the depth scale of the set, in units of the world: {instance:?}"
        );
    }

    #[test]
    fn a_painted_layer_whose_set_is_not_loaded_is_not_drawn() {
        let (mut sets, set) = texture_sets();
        let missing = AssetId::from_path("painted/missing.ron");
        let render = RenderWorld {
            camera: Some(camera_at(0, 0, 1.0)),
            painted_layers: vec![
                painted_layer(1, set, 0, 0, 256, 256),
                painted_layer(2, missing, 0, 0, 256, 256),
            ],
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut Tilesets::new(),
            &mut Sheets::new(),
            None,
            &mut sets,
        );

        assert_eq!(
            frame.instances.len(),
            1,
            "the picture whose maps are there is drawn, and the other is not"
        );
    }

    #[test]
    fn a_tile_that_is_off_the_picture_is_not_built() {
        let (mut store, tileset) = store();
        // The picture is 96 pixels, which is sixteen units to the right
        // of the camera. A row of eighteen tiles runs past it: the one
        // at the sixteenth unit touches the edge, and touching counts,
        // and the one past it is left out.
        let render = RenderWorld {
            camera: Some(camera_at(0, 0, 1.0)),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 18, vec![1; 18])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            Some((96, 96)),
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert_eq!(frame.instances.len(), 17);
    }

    #[test]
    fn without_a_picture_nothing_is_left_out() {
        let (mut store, tileset) = store();
        let render = RenderWorld {
            camera: Some(camera_at(0, 0, 1.0)),
            tile_layers: vec![layer(
                1,
                tileset,
                0,
                0,
                0,
                3,
                vec![1, 1, 1, 1, 1, 1, 1, 1, 1],
            )],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert_eq!(frame.instances.len(), 9);
    }

    #[test]
    fn the_far_tiles_are_drawn_first() {
        let (mut store, tileset) = store();
        // The near layer comes first in the extract, which is the order
        // of the identities; the far tile is drawn first all the same.
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![
                layer(1, tileset, 0, 0, 0, 1, vec![1]),
                layer(2, tileset, 0, 256, 0, 1, vec![2]),
            ],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert_eq!(frame.instances.len(), 2);
        assert!(
            frame.instances[0].depth > frame.instances[1].depth,
            "the far one is first"
        );
    }

    #[test]
    fn tiles_of_one_depth_keep_the_order_they_were_built_in() {
        let (mut store, tileset) = store();
        // Two tiles of a row are as far away as each other: the one at
        // the origin keeps its place, and the one to the right comes
        // after it.
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 2, vec![1, 2])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert_eq!(frame.instances[0].origin[0], 0.0);
        assert_eq!(frame.instances[1].origin[0], 6.0);
    }

    #[test]
    fn the_empty_tile_draws_nothing() {
        let (mut store, tileset) = store();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 3, vec![0, 1, 0])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert_eq!(frame.instances.len(), 1);
        assert_eq!(
            frame.instances[0].origin[0], 6.0,
            "the tile to the right of the empty one"
        );
    }

    #[test]
    fn a_tile_the_tileset_does_not_have_is_left_out() {
        let (mut store, tileset) = store();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 2, vec![9, 1])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert_eq!(frame.instances.len(), 1);
    }

    #[test]
    fn a_layer_whose_tileset_is_not_loaded_is_left_out() {
        let mut store = Tilesets::new();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, AssetId::new(), 0, 0, 0, 1, vec![1])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert_eq!(frame.instances.len(), 0);
    }

    #[test]
    fn a_layer_without_columns_is_left_out() {
        let (mut store, tileset) = store();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 0, vec![1])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert_eq!(frame.instances.len(), 0);
    }

    #[test]
    fn the_camera_the_extract_hands_over_is_the_one_the_tiles_are_drawn_with() {
        let (mut store, tileset) = store();
        // The camera stands two units to the right, so the tile at the
        // origin is two units to the left of it.
        let render = RenderWorld {
            camera: Some(camera_at(512, 0, 1.0)),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 1, vec![1])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert!((frame.instances[0].origin[0] + 12.0).abs() < 1.0e-4);
    }

    #[test]
    fn the_zoom_of_the_camera_scales_the_tiles() {
        let (mut store, tileset) = store();
        let render = RenderWorld {
            camera: Some(camera_at(0, 0, 2.0)),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 1, vec![1])],
            sprites: Vec::new(),
            lights: Vec::new(),
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert_eq!(frame.instances[0].edge_x, [12.0, 0.0]);
        assert!((frame.instances[0].edge_y[1] + 6.0).abs() < 1.0e-4);
    }

    /// A store with one tileset of three tiles: tile 1 is the water (the
    /// material 7), tile 2 is the bank (the material 1).
    fn water_tiles() -> (Tilesets, AssetId) {
        let id = AssetId::new();
        let mut store = Tilesets::new();
        store.insert(
            id,
            TilesetAsset {
                file: TilesetFile {
                    version: 1,
                    tiles: vec![
                        TileDef {
                            albedo: Rgba8::BLACK,
                            ..TileDef::default()
                        },
                        TileDef {
                            albedo: Rgba8::new(44, 108, 148, 255),
                            material: 7,
                            ..TileDef::default()
                        },
                        TileDef {
                            albedo: Rgba8::new(86, 118, 78, 255),
                            material: 1,
                            ..TileDef::default()
                        },
                    ],
                },
            },
        );
        (store, id)
    }

    /// A body of water over a region, of a tile material.
    fn water(id: u64, x: i32, y: i32, level: i32, material: Option<u32>) -> ExtractedWaterBody {
        ExtractedWaterBody {
            identity: SimId::new(id),
            position: Vec2Fx::new(x, y),
            level,
            size: Vec2Fx::new(2048, 2048),
            tile_material: material,
        }
    }

    #[test]
    fn the_water_mask_marks_the_tiles_of_the_material() {
        let (mut store, tileset) = water_tiles();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 3, vec![1, 2, 1, 1, 1, 2])],
            water: vec![water(1, 0, 0, 64, Some(7))],
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            Some((96, 96)),
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        let region = frame.water.expect("the body of water is there");
        assert_eq!((region.columns, region.rows), (3, 2));
        assert_eq!(region.origin, Vec2Fx::ZERO);
        // The water tile is 1: the first row is water, bank, water; the
        // second is water, water, bank.
        assert_eq!(region.mask, vec![255, 0, 255, 255, 255, 0]);
        assert!(
            region.is_water(Vec2Fx::new(0, 0)),
            "the water at the origin"
        );
        assert!(!region.is_water(Vec2Fx::new(256, 0)), "the bank between");
        assert!(
            region.is_water(Vec2Fx::new(512, 0)),
            "the water to the right"
        );
    }

    #[test]
    fn the_mask_is_built_on_the_grid_of_the_layer() {
        let (mut store, tileset) = water_tiles();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 512, 256, 0, 2, vec![1, 1])],
            water: vec![water(1, 512, 256, 64, Some(7))],
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        let region = frame.water.expect("the body of water is there");
        assert_eq!(region.origin, Vec2Fx::new(512, 256));
        assert!(region.is_water(Vec2Fx::new(512, 256)));
        assert!(
            region.is_water(Vec2Fx::new(700, 300)),
            "the middle of the tile"
        );
        assert!(
            !region.is_water(Vec2Fx::new(512 - 1, 256)),
            "before the layer"
        );
        assert!(
            !region.is_water(Vec2Fx::new(512, 256 + 512)),
            "past the layer"
        );
    }

    #[test]
    fn a_body_of_no_material_is_water_over_the_whole_layer() {
        let (mut store, tileset) = water_tiles();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 2, vec![1, 2])],
            water: vec![water(1, 0, 0, 64, None)],
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        let region = frame.water.expect("the body of water is there");
        assert_eq!(region.mask, vec![255, 255]);
    }

    #[test]
    fn a_scene_of_no_water_has_no_mask() {
        let (mut store, tileset) = water_tiles();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 2, vec![1, 2])],
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert!(frame.water.is_none());
    }

    #[test]
    fn a_body_of_water_outside_every_layer_has_no_mask() {
        let (mut store, tileset) = water_tiles();
        let render = RenderWorld {
            camera: Some(camera()),
            tile_layers: vec![layer(1, tileset, 0, 0, 0, 2, vec![1, 2])],
            water: vec![water(1, 4096, 4096, 64, Some(7))],
            ..RenderWorld::default()
        };

        let frame = build_scene(
            &render,
            None,
            &mut store,
            &mut Sheets::new(),
            None,
            &mut TextureSets::new(),
        );

        assert!(frame.water.is_none(), "the body is over no tile");
    }

    #[test]
    fn the_texel_of_a_place_outside_the_mask_is_none() {
        let region = WaterRegion {
            origin: Vec2Fx::ZERO,
            columns: 2,
            rows: 1,
            mask: vec![255, 0],
        };

        assert_eq!(region.texel(Vec2Fx::new(0, 0)), Some(0));
        assert_eq!(
            region.texel(Vec2Fx::new(255, 255)),
            Some(0),
            "the edge of the tile"
        );
        assert_eq!(region.texel(Vec2Fx::new(256, 0)), Some(1));
        assert_eq!(region.texel(Vec2Fx::new(512, 0)), None, "past the mask");
        assert_eq!(region.texel(Vec2Fx::new(-1, 0)), None, "before the mask");
    }
}
