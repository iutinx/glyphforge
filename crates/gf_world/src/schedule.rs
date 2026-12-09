//! The schedule of the simulation, over the ECS.
//!
//! The simulation runs in four stages (docs/architecture.md 5.2), and
//! each stage is a schedule of its own. The stages run in the order of
//! the stages, and the systems of a stage run in the order they were
//! added in.

use bevy_ecs::schedule::{IntoScheduleConfigs, Schedule, ScheduleLabel};
use bevy_ecs::system::ScheduleSystem;
use bevy_ecs::world::World;

use gf_sim::schedule::SimStage;

/// The label of a stage of the simulation.
///
/// The label is what tells one schedule of a stage from another.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct StageLabel(pub SimStage);

/// The schedule of the simulation.
pub struct WorldSchedule {
    /// The schedules of the stages, in the order of the stages.
    stages: Vec<(SimStage, Schedule)>,
}

impl Default for WorldSchedule {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldSchedule {
    /// A schedule with no systems.
    #[must_use]
    pub fn new() -> Self {
        Self { stages: Vec::new() }
    }

    /// Adds a system to a stage.
    ///
    /// The stage is made when the first system goes into it.
    pub fn add<M>(&mut self, stage: SimStage, system: impl IntoScheduleConfigs<ScheduleSystem, M>) {
        if let Some((_, schedule)) = self.stages.iter_mut().find(|(known, _)| *known == stage) {
            schedule.add_systems(system);
        } else {
            let mut schedule = Schedule::new(StageLabel(stage));
            schedule.add_systems(system);
            self.stages.push((stage, schedule));
        }
    }

    /// Runs the stages, in order.
    ///
    /// A stage that cannot be built is logged and skipped: a broken
    /// system must not stop the game (docs/architecture.md 1.4).
    pub fn run(&mut self, world: &mut World) {
        for (stage, schedule) in &mut self.stages {
            if let Err(error) = schedule.initialize(world) {
                tracing::error!(?stage, %error, "the stage could not be built");
                continue;
            }
            schedule.run(world);
        }
    }

    /// How many stages the schedule holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.stages.len()
    }

    /// Whether the schedule holds no stages.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.stages.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use bevy_ecs::system::ResMut;

    use crate::ecs::Resource;

    /// A resource that counts the ticks.
    #[derive(Resource, Default)]
    struct Counter(u32);

    /// A system that counts.
    fn count(mut counter: ResMut<Counter>) {
        counter.0 += 1;
    }

    #[test]
    fn the_stages_run_in_order() {
        let mut world = World::new();
        world.init_resource::<Counter>();
        let mut schedule = WorldSchedule::new();
        schedule.add(SimStage::Cleanup, count);
        schedule.add(SimStage::Update, count);
        schedule.add(SimStage::PreUpdate, count);

        schedule.run(&mut world);
        assert_eq!(world.resource::<Counter>().0, 3);

        schedule.run(&mut world);
        assert_eq!(world.resource::<Counter>().0, 6);
    }

    #[test]
    fn the_schedule_counts_its_stages() {
        let mut schedule = WorldSchedule::new();
        assert!(schedule.is_empty());

        schedule.add(SimStage::Update, count);
        schedule.add(SimStage::Update, count);
        assert_eq!(schedule.len(), 1, "the two systems share a stage");
    }
}
