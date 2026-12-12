//! The tileset: what the tiles of a layer are drawn with.
//!
//! A tileset is a file of its own, and it says, for every tile of a
//! layer, the four things the scene pass writes into the G-buffer: the
//! colour of the surface, the way it faces, which material it is, and
//! how high the tile sits above the ground of its layer
//! (docs/architecture.md 7.3, 8.3). The v1 tileset is flat: a tile is
//! one colour and one normal. The textures of tiles come with the
//! sprites and the painted layers, where the atlas machinery is needed
//! anyway.
//!
//! The tile of a layer is one unit of the world wide and deep, which is
//! what the projection draws it as. A tile of the layer at `x` and `y`
//! stands at the position of the layer, `x` units to the right and `y`
//! units ahead.
//!
//! **Tile zero draws nothing.** It is the empty tile of a layer, the way
//! glyph zero is the space of a cell (docs/architecture.md 8.4). The
//! tiles of the file are numbered from one: the first tile in the list
//! is tile one, and the file may still describe a tile zero, which the
//! scene pass ignores.
//!
//! The file is a versioned RON, so it is read through the asset layer,
//! watched like the other files are, and refused when its version is
//! one the engine does not know (docs/architecture.md 11.3).

use std::any::Any;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;

use gf_assets::{AssetError, AssetId, AssetLoader, FileSource, Versioned, read_versioned};
use gf_cellgrid::color::Rgba8;
use serde::{Deserialize, Serialize};

/// The version of the format of the tileset file.
pub const TILESET_FILE_VERSION: u32 = 1;

/// The tileset as it is written to disk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TilesetFile {
    /// The version of the format.
    pub version: u32,
    /// The tiles, by their id: the tile at place `i` of the list is tile
    /// `i`, and tile zero is the empty one.
    pub tiles: Vec<TileDef>,
}

impl Versioned for TilesetFile {
    const VERSION: u32 = TILESET_FILE_VERSION;
}

/// One tile of the tileset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TileDef {
    /// The colour of the surface.
    pub albedo: Rgba8,
    /// The way the surface faces.
    #[serde(default)]
    pub normal: SurfaceNormal,
    /// Which material the surface is, for the lighting and the glyphize.
    #[serde(default)]
    pub material: u16,
    /// How high the tile sits above the ground of its layer, in
    /// sub-units. A raised tile is a floor one unit up, not a wall: the
    /// faces of walls come with the painted layers.
    #[serde(default)]
    pub height: i32,
}

/// The direction a surface faces, in the world.
///
/// `x` is to the right, `y` is forward along the ground and `z` is up
/// (docs/architecture.md 7.1). A surface that faces up is the default,
/// and it is what the ground that is not drawn reads as.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceNormal {
    /// How much of the normal is to the right.
    pub x: f32,
    /// How much of it is forward.
    pub y: f32,
    /// How much of it is up.
    pub z: f32,
}

impl Default for SurfaceNormal {
    /// The face-up normal.
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        }
    }
}

impl SurfaceNormal {
    /// Encodes the normal the way the G-buffer stores it: the three
    /// numbers are carried from minus one to one into zero to 255, and
    /// the fourth byte is spare. The bytes are packed red first, which
    /// is the packing the cell colours use.
    #[must_use]
    pub fn encode(self) -> u32 {
        u32::from_le_bytes([encoded(self.x), encoded(self.y), encoded(self.z), 0])
    }
}

/// One channel of a normal, encoded.
fn encoded(value: f32) -> u8 {
    let value = if value.is_finite() { value } else { 0.0 };
    let value = value.clamp(-1.0, 1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        ((value * 0.5 + 0.5) * 255.0).round() as u8
    }
}

/// The tileset as the renderer holds it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TilesetAsset {
    /// What the file says.
    pub file: TilesetFile,
}

impl TilesetAsset {
    /// The definition of a tile, by its id. Tile zero draws nothing, so
    /// it has no definition.
    #[must_use]
    pub fn tile(&self, id: u32) -> Option<&TileDef> {
        if id == 0 {
            return None;
        }
        self.file.tiles.get(usize::try_from(id).ok()?)
    }
}

/// The loader of a tileset.
#[derive(Clone, Copy, Debug, Default)]
pub struct TilesetLoader;

impl AssetLoader for TilesetLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: TilesetFile = read_versioned(bytes, path, &[], files.is_strict(), &["tiles"])?;
        Ok(Box::new(TilesetAsset { file }))
    }
}

/// The tilesets the renderer knows, by the identity of their asset.
///
/// The identity is the one the asset layer handed out, and it is the one
/// the layers of the world name. A layer whose tileset is not here is
/// skipped, with one warning for it, not one every frame.
#[derive(Debug, Default)]
pub struct Tilesets {
    by_id: BTreeMap<AssetId, TilesetAsset>,
    warned: BTreeSet<AssetId>,
    warned_tiles: BTreeSet<(AssetId, u32)>,
}

impl Tilesets {
    /// A store with nothing in it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts a tileset in the store.
    pub fn insert(&mut self, id: AssetId, tileset: TilesetAsset) {
        self.by_id.insert(id, tileset);
    }

    /// The tileset of an identity.
    #[must_use]
    pub fn get(&self, id: AssetId) -> Option<&TilesetAsset> {
        self.by_id.get(&id)
    }

    /// Says once that a tileset is missing.
    pub fn warn_missing(&mut self, id: AssetId) {
        if self.warned.insert(id) {
            tracing::warn!(
                ?id,
                "the tileset of a layer is not loaded; the layer is not drawn"
            );
        }
    }

    /// Says once that a tile of a tileset does not exist.
    pub fn warn_tile(&mut self, id: AssetId, tile: u32) {
        if self.warned_tiles.insert((id, tile)) {
            tracing::warn!(
                ?id,
                tile,
                "the tileset does not have the tile; it is not drawn"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tile of a colour, with the rest of it the default.
    fn tile(albedo: Rgba8) -> TileDef {
        TileDef {
            albedo,
            ..TileDef::default()
        }
    }

    #[test]
    fn a_tileset_survives_the_round_trip() {
        let file = TilesetFile {
            version: TILESET_FILE_VERSION,
            tiles: vec![
                tile(Rgba8::new(86, 125, 70, 255)),
                TileDef {
                    albedo: Rgba8::new(120, 120, 128, 255),
                    normal: SurfaceNormal {
                        x: 0.0,
                        y: -1.0,
                        z: 0.0,
                    },
                    material: 7,
                    height: 256,
                },
            ],
        };
        let text = ron::to_string(&file).expect("the tileset is written");
        let read: TilesetFile = ron::from_str(&text).expect("the tileset is read");
        assert_eq!(read, file);
    }

    #[test]
    fn a_tile_written_with_its_albedo_alone_is_written() {
        // The fields that are not in the file are the defaults: the
        // face-up normal, no material, on the ground.
        let text = "(version: 1, tiles: [(albedo: (r: 1, g: 2, b: 3, a: 255))])";
        let read: TilesetFile = ron::from_str(text).expect("the tileset is read");
        assert_eq!(read.tiles.len(), 1);
        assert_eq!(read.tiles[0].normal, SurfaceNormal::default());
        assert_eq!(read.tiles[0].material, 0);
        assert_eq!(read.tiles[0].height, 0);
    }

    #[test]
    fn the_tile_of_an_id_is_the_tile_at_the_place() {
        let tileset = TilesetAsset {
            file: TilesetFile {
                version: 1,
                tiles: vec![tile(Rgba8::BLACK), tile(Rgba8::WHITE)],
            },
        };

        assert!(tileset.tile(0).is_none(), "tile zero draws nothing");
        assert!(tileset.tile(1).is_some());
        assert!(tileset.tile(2).is_none(), "there is no second tile");
        assert!(tileset.tile(u32::MAX).is_none());
    }

    #[test]
    fn a_normal_is_carried_from_minus_one_to_one_into_a_byte() {
        // The three numbers of the normal are encoded, and the fourth
        // byte is spare. Red is in the low byte, as with the colours.
        assert_eq!(
            SurfaceNormal {
                x: 0.0,
                y: 0.0,
                z: 1.0
            }
            .encode(),
            0x00FF_8080
        );
        assert_eq!(
            SurfaceNormal {
                x: -1.0,
                y: 1.0,
                z: 0.0
            }
            .encode(),
            0x0080_FF00
        );
        assert_eq!(
            SurfaceNormal {
                x: 0.5,
                y: 0.5,
                z: 0.5
            }
            .encode(),
            0x00BF_BFBF
        );
        assert_eq!(
            SurfaceNormal {
                x: 9.0,
                y: f32::NAN,
                z: -4.0
            }
            .encode(),
            0x0000_80FF,
            "a normal that is out of range is clamped, and one that is not a number is an up one"
        );
    }
}
