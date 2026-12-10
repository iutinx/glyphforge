//! The demo scene: a camera, and the tile layers of a small world.
//!
//! The scene is what the extract hands to the renderer, and what the
//! scene pass draws into the G-buffer. It is spawned once, when the
//! plugin is built, and it does not move: the world of it is static, and
//! the moving things of a world come with the slices that need them.
//!
//! The tiles are numbered the way the tileset names them: tile one is
//! the grass, tile two the stone, tile three the water, tile four the
//! dirt, and tile five the raised one. Tile zero is the empty tile, and
//! the lake of the map is made of it: the world does not draw there, and
//! what the world does not draw shows through as what the G-buffer was
//! cleared to.
//!
//! The camera stands at the corner of the map, zoomed in four times: a
//! tile of the map is twenty-four pixels wide on the screen, so the
//! window shows the corner of the map, and the rest of it is culled
//! before anything is drawn.

use gf_app::App;
use gf_core::fixed::{SUB, Vec2Fx};
use gf_core::glam::UVec2;
use gf_core::ids::AssetId;
use gf_world::camera::Camera25;
use gf_world::components::{TileLayer, Transform25};

use crate::plugin::repository_root;

/// The file of the tileset, relative to the root of the repository.
///
/// Edit this file while the sandbox runs and the map changes: the file
/// is watched, like the colours of the picture are.
pub const TILESET_FILE: &str = "games/sandbox/assets/tileset.ron";

/// The file of the tileset.
pub fn tileset_path() -> std::path::PathBuf {
    repository_root().join(TILESET_FILE)
}

/// The size of the map, in tiles.
pub const MAP: UVec2 = UVec2::new(64, 80);

/// The size of the platform the second layer holds, in tiles.
pub const PLATFORM: UVec2 = UVec2::new(6, 5);

/// Where the platform stands, in units of the world.
const PLATFORM_AT: (i32, i32) = (16, 14);

/// How high the platform layer is, in sub-units.
const PLATFORM_HEIGHT: i32 = SUB;

/// Spawns the demo scene: the camera, and the two layers of the map.
pub fn spawn(app: &mut App, tileset: AssetId) {
    let mut camera = Camera25::new();
    camera.zoom = 4.0;
    app.spawn((Transform25::at(Vec2Fx::new(0, 0)), camera));

    app.spawn((
        Transform25::at(Vec2Fx::new(0, 0)),
        TileLayer {
            tileset,
            tiles: ground(),
            columns: MAP.x,
            height: 0,
        },
    ));

    app.spawn((
        Transform25::at(Vec2Fx::new(
            PLATFORM_AT.0.saturating_mul(SUB),
            PLATFORM_AT.1.saturating_mul(SUB),
        )),
        TileLayer {
            tileset,
            tiles: platform(),
            columns: PLATFORM.x,
            height: PLATFORM_HEIGHT,
        },
    ));
}

/// The map of the ground: grass, a road of stone, a plot of dirt, a
/// lake that is not drawn at all, and a fence of raised tiles.
fn ground() -> Vec<u32> {
    let count = usize::try_from(u64::from(MAP.x) * u64::from(MAP.y)).unwrap_or(0);
    let mut tiles = vec![1_u32; count];
    let mut at = |x: u32, y: u32, id: u32| {
        let index = usize::try_from(u64::from(y) * u64::from(MAP.x) + u64::from(x)).unwrap_or(0);
        if index < tiles.len() {
            tiles[index] = id;
        }
    };

    // The road of stone, across the map.
    for x in 0..MAP.x {
        for y in 8..=9 {
            at(x, y, 2);
        }
    }

    // The plot of dirt, in the corner.
    for x in 2..7 {
        for y in 2..6 {
            at(x, y, 4);
        }
    }

    // The lake: the world does not draw there.
    for y in 0..MAP.y {
        for x in 0..MAP.x {
            let dx = f64::from(x) - 13.0;
            let dy = f64::from(y) - 10.0;
            if dx * dx + dy * dy < 25.0 {
                at(x, y, 0);
            }
        }
    }

    // The fence of raised tiles.
    for x in 0..8 {
        at(x, 14, 5);
    }

    tiles
}

/// The map of the platform: stone, with a rim of raised tiles.
fn platform() -> Vec<u32> {
    let count = usize::try_from(u64::from(PLATFORM.x) * u64::from(PLATFORM.y)).unwrap_or(0);
    let mut tiles = Vec::with_capacity(count);
    for y in 0..PLATFORM.y {
        for x in 0..PLATFORM.x {
            let rim = x == 0 || y == 0 || x == PLATFORM.x - 1 || y == PLATFORM.y - 1;
            tiles.push(if rim { 5 } else { 2 });
        }
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_is_the_size_it_says() {
        let tiles = ground();
        assert_eq!(
            tiles.len(),
            usize::try_from(u64::from(MAP.x) * u64::from(MAP.y)).unwrap_or(0)
        );
        let platform_tiles = platform();
        assert_eq!(
            platform_tiles.len(),
            usize::try_from(u64::from(PLATFORM.x) * u64::from(PLATFORM.y)).unwrap_or(0)
        );
    }

    #[test]
    fn the_lake_of_the_map_is_empty() {
        // The middle of the lake is at tile thirteen, ten.
        let tiles = ground();
        let index = usize::try_from(10_u64 * u64::from(MAP.x) + 13).unwrap_or(0);
        assert_eq!(tiles[index], 0, "the lake is not drawn");
        let index = 0;
        assert_eq!(tiles[index], 1, "the corner of the map is grass");
    }

    #[test]
    fn the_rim_of_the_platform_is_raised() {
        let tiles = platform();
        assert_eq!(tiles[0], 5, "the corner of the rim is raised");
        let inside = usize::try_from(u64::from(PLATFORM.x) + 1).unwrap_or(0);
        assert_eq!(tiles[inside], 2, "the stone of the platform is not");
    }
}
