//! The ECS, behind the engine's own paths.
//!
//! The engine does not use the ECS crate directly: everything goes
//! through this module, so that a swap of the crate stays local
//! (docs/architecture.md 4.2, decision D6).

use gf_core::ids::SimId;
use gf_sim::ids::SimIdAllocator;

use crate::components::Identity;

pub use bevy_ecs::bundle::Bundle;
pub use bevy_ecs::component::{Component, Mutable};
pub use bevy_ecs::entity::Entity;
pub use bevy_ecs::query::{Added, Changed, Or, QueryBuilder, QueryState, With, Without};
pub use bevy_ecs::resource::Resource;

/// A resource of the world that holds a value of any kind.
///
/// The game does not name the ECS crate: it puts its own types in the
/// world through this wrapper, which the facade owns. The value is
/// mutable, because the systems of the game change it.
#[derive(Resource)]
pub struct Stored<T>(pub T);

impl<T> std::ops::Deref for Stored<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> std::ops::DerefMut for Stored<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

pub use bevy_ecs::schedule::{IntoScheduleConfigs, Schedule, ScheduleLabel, SystemSet};
pub use bevy_ecs::system::ScheduleSystem;
pub use bevy_ecs::system::{Commands, Query, Res, ResMut};
pub use bevy_ecs::world::{EntityMut, EntityRef, World};

/// Spawns an entity with a fresh identity.
///
/// The identity is handed out by the allocator of the simulation, so that
/// it is never reused within a run (docs/architecture.md 6.7).
pub fn spawn(world: &mut World, allocator: &mut SimIdAllocator) -> Entity {
    let identity = Identity(allocator.allocate());
    world.spawn(identity).id()
}

/// The entities of a query, in the order of their identity.
///
/// The order a query hands the entities over in is not a promise, so
/// where the order matters the entities are sorted by their identity
/// (docs/architecture.md 6.2, rule 6). The identity is unique and never
/// reused, so the order is the same on every machine.
#[must_use]
pub fn sorted_by_identity(
    entities: impl IntoIterator<Item = (SimId, Entity)>,
) -> Vec<(SimId, Entity)> {
    let mut found: Vec<(SimId, Entity)> = entities.into_iter().collect();
    found.sort_unstable();
    found
}

/// The entities of a query, with their identities, in the order of the
/// identities.
#[must_use]
pub fn identities_in_order(
    query: &mut Query<'_, '_, (Entity, &'static Identity)>,
) -> Vec<(SimId, Entity)> {
    sorted_by_identity(query.iter().map(|(entity, identity)| (identity.0, entity)))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::components::Transform25;

    #[test]
    fn an_entity_gets_an_identity_that_is_never_reused() {
        let mut world = World::new();
        let mut allocator = SimIdAllocator::new();

        let one = spawn(&mut world, &mut allocator);
        let other = spawn(&mut world, &mut allocator);

        assert_ne!(one, other);
        let mut state = world.query::<&Identity>();
        let identities: Vec<SimId> = state.iter(&world).map(|identity| identity.0).collect();
        assert_eq!(identities.len(), 2);
        assert_ne!(identities[0], identities[1]);
    }

    #[test]
    fn the_entities_of_a_query_are_sorted_by_their_identity() {
        let mut world = World::new();
        let mut allocator = SimIdAllocator::new();

        // The entities are spawned in the order of their identities, and
        // the query hands them over in the order of the world.
        for _ in 0..5 {
            let entity = spawn(&mut world, &mut allocator);
            world.entity_mut(entity).insert(Transform25::default());
        }

        let mut state = world.query::<(Entity, &Identity)>();
        let sorted = sorted_by_identity(
            state
                .iter(&world)
                .map(|(entity, identity)| (identity.0, entity)),
        );

        assert_eq!(sorted.len(), 5);
        let mut previous = None;
        for (identity, _) in sorted {
            if let Some(earlier) = previous {
                assert!(
                    earlier < identity,
                    "the order is the order of the identities"
                );
            }
            previous = Some(identity);
        }
    }
}
