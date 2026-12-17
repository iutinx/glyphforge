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
use gf_cellgrid::color::Rgba8;
use gf_core::dmath;
use gf_core::fixed::{SUB, Vec2Fx};
use gf_core::glam::UVec2;
use gf_core::ids::AssetId;
use gf_world::camera::Camera25;
use std::path::Path;

use gf_world::components::{Light25, LightKind, PaintedLayer, Sprite, TileLayer, Transform25};

use crate::plugin::repository_root;

/// The file of the tileset, relative to the root of the repository.
///
/// Edit this file while the sandbox runs and the map changes: the file
/// is watched, like the colours of the picture are.
pub const TILESET_FILE: &str = "games/sandbox/assets/tileset.ron";

/// The file of the sprite sheet, relative to the root of the repository.
///
/// Edit this file while the sandbox runs and the wanderer changes: the
/// file is watched, like the tileset is.
pub const SHEET_FILE: &str = "games/sandbox/assets/wanderer.ron";

/// The file of the tileset.
pub fn tileset_path() -> std::path::PathBuf {
    repository_root().join(TILESET_FILE)
}

/// The file of the sprite sheet.
pub fn sheet_path() -> std::path::PathBuf {
    repository_root().join(SHEET_FILE)
}

/// The size of the map, in tiles.
pub const MAP: UVec2 = UVec2::new(64, 80);

/// The size of the platform the second layer holds, in tiles.
pub const PLATFORM: UVec2 = UVec2::new(6, 5);

/// Where the platform stands, in units of the world.
const PLATFORM_AT: (i32, i32) = (16, 14);

/// How high the platform layer is, in sub-units.
const PLATFORM_HEIGHT: i32 = SUB;

/// The middle of the lamp's walk, in units of the world.
const LAMP_MIDDLE: (f32, f32) = (24.0, 24.0);

/// How far the lamp walks from the middle, in units.
const LAMP_ORBIT: f32 = 7.0;

/// How high the lamp is, in sub-units.
const LAMP_HEIGHT: i32 = SUB;

/// How far the lamp reaches, in sub-units.
const LAMP_REACH: i32 = 6 * SUB;

/// How bright the lamp is, out of 255.
const LAMP_INTENSITY: u8 = 255;

/// The colour of the lamp: a warm one.
const LAMP_COLOUR: Rgba8 = Rgba8::new(255, 214, 150, 255);

/// How many ticks a walk round takes.
const LAMP_TICKS: u64 = 360;

/// The light of the world: the sky before the dawn.
const SKY: Rgba8 = Rgba8::new(190, 205, 225, 255);

/// How bright the sky is, out of 255.
const SKY_INTENSITY: u8 = 150;

/// Where the lamp stands at a tick.
///
/// A pure function of the tick: the lamp goes round the platform, and the
/// numbers are the ones of `libm`, so the picture is the same on every
/// machine (docs/architecture.md 6.2).
#[must_use]
pub fn lamp_at(tick: u64) -> Vec2Fx {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let turn = (tick % LAMP_TICKS) as f32 / LAMP_TICKS as f32;
    let angle = turn * std::f32::consts::TAU;
    Vec2Fx::from_units(
        LAMP_MIDDLE.0 + dmath::cosf(angle) * LAMP_ORBIT,
        LAMP_MIDDLE.1 + dmath::sinf(angle) * LAMP_ORBIT,
    )
}

/// Where the wanderer stands, in units of the world.
const WANDERER_AT: (i32, i32) = (3, 6);

/// How big the wanderer is, in sub-units: a unit wide and two tall.
const WANDERER_SIZE: (i32, i32) = (SUB, 2 * SUB);

/// The path of the texture set of the painted layer of the demo.
#[must_use]
pub fn painted_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/painted/cliff.texture.ron")
}

/// Spawns the painted layer of the demo: a wall of rock behind the world.
///
/// The layer names its texture set by the path of the file, and the id of
/// a path is the same on every machine and in every build
/// (docs/architecture.md 11.1), so the scene needs no patching.
pub fn spawn_painted_layer(app: &mut App) {
    app.spawn((
        Transform25::at(Vec2Fx::new(0, 14 * SUB)),
        PaintedLayer {
            texture_set: AssetId::from_path("painted/cliff.texture.ron"),
            // Sixteen units wide and six tall: a wall behind the map.
            // How deep it is is said by the maps of its set.
            size: Vec2Fx::new(16 * SUB, 6 * SUB),
        },
    ));
}

/// Spawns the wanderer: a sprite that names the sheet, standing on the
/// grass beside the road.
pub fn spawn_wanderer(app: &mut App, sheet: AssetId) {
    app.spawn((
        Transform25 {
            position: Vec2Fx::new(
                WANDERER_AT.0.saturating_mul(SUB),
                WANDERER_AT.1.saturating_mul(SUB),
            ),
            height: 0,
        },
        Sprite {
            sheet,
            frame: 0,
            size: Vec2Fx::new(WANDERER_SIZE.0, WANDERER_SIZE.1),
        },
    ));
}

/// Spawns the demo scene: the camera, the lights, and the two layers of
/// the map.
pub fn spawn(app: &mut App, tileset: AssetId) {
    let mut camera = Camera25::new();
    camera.zoom = 4.0;
    app.spawn((Transform25::at(Vec2Fx::new(0, 0)), camera));

    // The light of the world, and the lamp that walks it. The lamp is
    // where the walk says at the first tick, until the simulation moves
    // it.
    app.spawn((
        Transform25::at(Vec2Fx::ZERO),
        Light25 {
            kind: LightKind::Ambient,
            radius: 0,
            intensity: SKY_INTENSITY,
            colour: SKY,
            ground_colour: None,
        },
    ));
    app.spawn((
        Transform25 {
            position: lamp_at(0),
            height: LAMP_HEIGHT,
        },
        Light25 {
            kind: LightKind::Point,
            radius: LAMP_REACH,
            intensity: LAMP_INTENSITY,
            colour: LAMP_COLOUR,
            ground_colour: None,
        },
    ));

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

    #[test]
    fn the_lamp_walks_round_the_platform() {
        let start = lamp_at(0);
        let expected = Vec2Fx::from_units(LAMP_MIDDLE.0 + LAMP_ORBIT, LAMP_MIDDLE.1);
        assert_eq!(
            start, expected,
            "the walk starts at the right of the middle"
        );

        let quarter = lamp_at(LAMP_TICKS / 4).to_units();
        assert!(
            (quarter.0 - LAMP_MIDDLE.0).abs() < 0.01,
            "x is {}",
            quarter.0
        );
        assert!(
            (quarter.1 - LAMP_MIDDLE.1 - LAMP_ORBIT).abs() < 0.01,
            "y is {}",
            quarter.1
        );

        // A walk round comes back to where it started.
        assert_eq!(lamp_at(LAMP_TICKS), start);
    }

    #[test]
    fn the_lamp_stands_still_between_two_ticks_only_when_the_tick_is() {
        // The place is a pure function of the tick: the same tick gives
        // the same place, and the half of the walk is the other side.
        for tick in 0..LAMP_TICKS {
            assert_eq!(lamp_at(tick), lamp_at(tick));
        }
        assert_ne!(lamp_at(0), lamp_at(LAMP_TICKS / 2));
    }
}
