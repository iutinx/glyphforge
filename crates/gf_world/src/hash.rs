//! The hash of the state of the world.
//!
//! The hash is what says whether two runs are the same run: it is taken
//! over the state of the world in a canonical order, and a replay holds
//! the ones of its checkpoints (docs/architecture.md 6.5).
//!
//! The entities are hashed in the order of their identities, because the
//! order a query hands them over in is not a promise
//! (docs/architecture.md 6.2, rule 6).

use gf_core::ids::SimId;
use gf_sim::hash::StateHash;

use crate::components::{Identity, Transform25};
use crate::ecs::{Entity, World};

/// The hash of the state of the world.
///
/// Every entity with an identity is in it, in the order of the
/// identities, with where it is. The entities without a transform are in
/// it too, so that a thing that appears or disappears changes the hash.
#[must_use]
pub fn state_hash(world: &mut World) -> StateHash {
    let mut hash = StateHash::new();

    let mut found: Vec<(SimId, Entity)> = {
        let mut state = world.query::<(Entity, &Identity)>();
        state
            .iter(world)
            .map(|(entity, identity)| (identity.0, entity))
            .collect()
    };
    found.sort_unstable();

    for (identity, entity) in found {
        hash.write_u64(identity.as_u64());
        let Some(transform) = world.get::<Transform25>(entity) else {
            hash.write_i32(0);
            continue;
        };
        hash.write_i32(transform.position.x);
        hash.write_i32(transform.position.y);
        hash.write_i32(transform.height);
    }

    hash.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    use gf_core::fixed::Vec2Fx;
    use gf_sim::ids::SimIdAllocator;

    use crate::ecs::{Stored, spawn};

    /// A world with a few things in it.
    fn world_with(count: u32) -> (World, SimIdAllocator) {
        let mut world = World::new();
        let mut allocator = SimIdAllocator::new();
        for index in 0..count {
            let entity = spawn(&mut world, &mut allocator);
            let position = Vec2Fx::new(i32::try_from(index).unwrap_or(0) * 256, 0);
            world.entity_mut(entity).insert(Transform25::at(position));
        }
        (world, allocator)
    }

    #[test]
    fn two_worlds_in_the_same_state_have_the_same_hash() {
        let (mut one, _) = world_with(3);
        let (mut other, _) = world_with(3);
        assert_eq!(state_hash(&mut one), state_hash(&mut other));
    }

    #[test]
    fn a_world_in_another_state_has_another_hash() {
        let (mut one, _) = world_with(3);
        let (mut other, _) = world_with(4);
        assert_ne!(state_hash(&mut one), state_hash(&mut other));
    }

    #[test]
    fn the_order_of_the_entities_does_not_change_the_hash() {
        // Two worlds with the same things in them, but the things were
        // put there in another order, so a query hands them over in
        // another order too.
        let mut one = World::new();
        let first = one.spawn(Identity(SimId::new(1))).id();
        one.entity_mut(first)
            .insert(Transform25::at(Vec2Fx::new(0, 0)));
        let second = one.spawn(Identity(SimId::new(2))).id();
        one.entity_mut(second)
            .insert(Transform25::at(Vec2Fx::new(256, 0)));

        let mut other = World::new();
        let other_second = other.spawn(Identity(SimId::new(2))).id();
        other
            .entity_mut(other_second)
            .insert(Transform25::at(Vec2Fx::new(256, 0)));
        let other_first = other.spawn(Identity(SimId::new(1))).id();
        other
            .entity_mut(other_first)
            .insert(Transform25::at(Vec2Fx::new(0, 0)));

        assert_eq!(state_hash(&mut one), state_hash(&mut other));
    }

    #[test]
    fn a_thing_that_moves_changes_the_hash() {
        let (mut world, _) = world_with(1);
        let before = state_hash(&mut world);

        // The things of the game, and not the entity of the resources:
        // the world has one of those too.
        let entity = {
            let mut state = world.query::<(Entity, &Identity)>();
            state.iter(&world).next().expect("there is one").0
        };
        world
            .entity_mut(entity)
            .insert(Transform25::at(Vec2Fx::new(256, 0)));

        assert_ne!(before, state_hash(&mut world));
    }

    #[test]
    fn a_world_with_nothing_in_it_has_a_hash() {
        let (mut world, _) = world_with(0);
        assert_eq!(state_hash(&mut world), StateHash::new());
    }

    #[test]
    fn the_stored_wrapper_is_not_part_of_the_hash() {
        let (mut world, _) = world_with(1);
        let before = state_hash(&mut world);
        world.insert_resource(Stored(7_u32));
        assert_eq!(before, state_hash(&mut world));
    }
}
