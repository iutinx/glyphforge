//! World state snapshots for savegames and play-in-editor restore.
//!
//! Captures the deterministic ECS state in canonical `SimId` order and
//! wraps it in [`SaveContainer`] (`postcard` + header + checksum).

use std::io::{Read, Write};

use gf_core::time::Tick;
use gf_sim::ids::SimIdAllocator;
use gf_sim::snapshot::{SaveContainer, SaveHeader, SimSnapshot, SnapshotError};
use serde::{Deserialize, Serialize};

use crate::ecs::World;
use crate::hash::state_hash;
use crate::scene::{EntityBlueprint, SceneFile, spawn_scene};

/// Serializable snapshot of the ECS world and simulation allocator state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldSnapshot {
    /// Simulation tick when the snapshot was taken.
    pub tick: Tick,
    /// Next `SimId` raw counter so subsequent allocations stay deterministic.
    pub next_sim_id: u64,
    /// All entities with an [`Identity`](crate::Identity) in canonical `SimId` order.
    pub entities: Vec<EntityBlueprint>,
}

impl WorldSnapshot {
    /// Captures a deterministic snapshot of `world`.
    #[must_use]
    pub fn capture(world: &mut World, tick: Tick, next_sim_id: u64) -> Self {
        let scene = SceneFile::from_world(world, "snapshot");
        Self {
            tick,
            next_sim_id,
            entities: scene.entities,
        }
    }

    /// Restores this snapshot into `world`, clearing existing entities first.
    ///
    /// Returns `(tick, restored_allocator)`.
    pub fn restore(&self, world: &mut World) -> (Tick, SimIdAllocator) {
        world.clear_entities();
        let scene = SceneFile {
            version: crate::scene::SCENE_FILE_VERSION,
            name: "snapshot".to_string(),
            entities: self.entities.clone(),
        };
        let mut scratch_alloc = SimIdAllocator::new();
        let _ = spawn_scene(world, &scene, &mut scratch_alloc);
        let max_id = self
            .entities
            .iter()
            .filter_map(|e| e.sim_id.map(gf_core::ids::SimId::as_u64))
            .max()
            .unwrap_or(0);
        let next = self.next_sim_id.max(max_id.saturating_add(1));
        (self.tick, SimIdAllocator::from_next(next))
    }

    /// Wraps this snapshot in a versioned [`SaveContainer`] with canonical `state_hash`.
    #[must_use]
    pub fn into_container(
        self,
        world: &mut World,
        engine: impl Into<String>,
        game: impl Into<String>,
        seed: u64,
    ) -> SaveContainer<Self> {
        let hash = state_hash(world);
        let header = SaveHeader {
            version: gf_sim::snapshot::SAVE_FILE_VERSION,
            engine: engine.into(),
            game: game.into(),
            tick: self.tick,
            seed,
            state_hash: hash,
        };
        SaveContainer::new(header, self)
    }
}

impl SimSnapshot for WorldSnapshot {
    fn save(&self, w: &mut dyn Write) -> Result<(), SnapshotError> {
        let container = SaveContainer::new(
            SaveHeader {
                tick: self.tick,
                ..SaveHeader::default()
            },
            self.clone(),
        );
        container.save(w)
    }

    fn load(r: &mut dyn Read) -> Result<Self, SnapshotError> {
        let container = SaveContainer::<Self>::load(r)?;
        Ok(container.payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::Transform25;
    use crate::ecs::spawn;
    use gf_core::fixed::Vec2Fx;

    #[test]
    fn world_snapshot_save_and_restore_preserves_state_hash() {
        let mut world = World::new();
        let mut alloc = SimIdAllocator::new();
        let e = spawn(&mut world, &mut alloc);
        world
            .entity_mut(e)
            .insert(Transform25::at(Vec2Fx::new(512, -256)));

        let hash_before = state_hash(&mut world);
        let snap = WorldSnapshot::capture(&mut world, Tick::new(15), alloc.next_raw());

        let mut buf = Vec::new();
        snap.save(&mut buf).expect("save");

        // Mutate the world, then restore from the saved bytes.
        world.entity_mut(e).insert(Transform25::at(Vec2Fx::ZERO));
        assert_ne!(state_hash(&mut world), hash_before);

        let loaded = WorldSnapshot::load(&mut buf.as_slice()).expect("load");
        let (tick, restored_alloc) = loaded.restore(&mut world);
        assert_eq!(tick, Tick::new(15));
        assert_eq!(restored_alloc.next_raw(), alloc.next_raw());
        assert_eq!(state_hash(&mut world), hash_before);
    }
}
