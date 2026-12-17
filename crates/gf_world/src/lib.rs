//! ECS facade, components, 2.5D world, camera, scenes.
//!
//! Layer L3 (docs/architecture.md section 4.3).
//!
//! Owns: the ECS facade (re-exporting the ECS crate through engine paths
//! so that a swap stays local), core components (`Transform25`, `Sprite`,
//! `TileLayer`, `Material`, `Light25`, `Collider`...), 2.5D projection and
//! camera math, scene (de)serialization, prefab definitions.
//!
//! Exposes: `World`, `Schedule` wrappers, component types, `Scene`,
//! `Camera25`.
//!
//! Must not: import GPU or render code. Components describe *what* exists,
//! never *how it is drawn*.
//!
//! # The shape of the layer
//!
//! - [`ecs`] is the ECS, behind the engine's own paths: the engine does
//!   not name the ECS crate anywhere else, so a swap of it stays local.
//! - [`components`] are the components of the world. The positions are in
//!   fixed point, so the simulation is the same on every machine.
//! - [`schedule`] is the schedule of the simulation over the ECS: the
//!   four stages of the document, each a schedule of its own.
//! - [`camera`] is the camera of the world. The simulation owns it, and
//!   the presentation follows it.
//! - [`projection`] is the projection of the world onto the screen: the
//!   fixed-angle one a game picks, with its presets.
//!
//! The scene and the prefabs come with the rest of milestone 3.

pub mod camera;
pub mod components;
pub mod ecs;
pub mod hash;
pub mod projection;
pub mod reflect;
pub mod scene;
pub mod schedule;
pub mod settings;
pub mod snapshot;

pub use camera::{CAMERA_HYSTERESIS, Camera25, CameraSnap};
pub use components::{
    Collider, Identity, Light25, LightKind, Material, Mesh25, Name, Orientation25,
    PreviousOrientation, PreviousTransform, Sprite, TileLayer, Transform25, WaterBody,
    record_previous_transforms,
};
pub use ecs::{sorted_by_identity, spawn};
pub use hash::state_hash;
pub use projection::{Projection25, ScreenBox, ScreenPoint, WorldPoint};
pub use reflect::{InspectedComponent, TypeRegistry};
pub use scene::{
    EntityBlueprint, PREFAB_FILE_VERSION, PrefabFile, PrefabLoader, SCENE_FILE_VERSION, SceneFile,
    SceneLoader, spawn_prefab, spawn_scene,
};
pub use schedule::WorldSchedule;
pub use settings::{
    DitherMode, FullscreenMode, GRAPHICS_SETTINGS_FILE_VERSION, GraphicsSettings,
    GraphicsSettingsLoader, VsyncMode, WATER_SETTINGS_FILE_VERSION, WaterExemption, WaterSettings,
    WaterSettingsLoader,
};
pub use snapshot::WorldSnapshot;

pub use gf_core::fixed::Vec2Fx;
pub use gf_core::ids::SimId;
