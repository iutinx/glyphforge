//! ECS facade, components, 2.5D world, camera, scenes.
//!
//! Layer L3 (docs/architecture.md section 4.3).
//!
//! Owns: the ECS facade (re-exporting the ECS crate through engine paths so
//! that a swap stays local), core components (`Transform25`, `Sprite`,
//! `TileLayer`, `Material`, `Light25`, `Collider`, ...), 2.5D projection and
//! camera math, scene serialisation and prefab definitions.
//!
//! Exposes: `World`, schedule wrappers, component types, `Scene`,
//! `Camera25`.
//!
//! Must not: import GPU or render code. Components describe what exists,
//! never how it is drawn.
