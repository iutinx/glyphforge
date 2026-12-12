//! The schedule of the simulation.
//!
//! The simulation runs in four stages, in the order of
//! docs/architecture.md 5.2. The schedule holds the systems of each stage
//! and runs them in the order they were added in, which is the order the
//! rules of the game expect.
//!
//! The schedule is written over a world of any type, because the
//! simulation layer does not know what the world is: `gf_world` wraps its
//! own world in it.

/// The stages of the simulation, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SimStage {
    /// The input of the tick is applied and the tick counter goes up.
    PreUpdate,
    /// The rules of the game.
    Update,
    /// The collisions, the spawns and the despawns are resolved.
    PostUpdate,
    /// The bookkeeping of the end of the tick, and the state hash.
    Cleanup,
}

impl SimStage {
    /// The name of the stage, as the label of its schedule.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::PreUpdate => "sim.pre_update",
            Self::Update => "sim.update",
            Self::PostUpdate => "sim.post_update",
            Self::Cleanup => "sim.cleanup",
        }
    }

    /// The stages, in the order they run.
    pub const ALL: [SimStage; 4] = [
        SimStage::PreUpdate,
        SimStage::Update,
        SimStage::PostUpdate,
        SimStage::Cleanup,
    ];
}

/// A system of the simulation: something that runs in a stage.
pub type SimSystem<W> = Box<dyn FnMut(&mut W)>;

/// The schedule of the simulation: the systems of the stages.
pub struct SimSchedule<W> {
    /// The systems, with the stage of each.
    systems: Vec<(SimStage, SimSystem<W>)>,
}

impl<W> Default for SimSchedule<W> {
    fn default() -> Self {
        Self::new()
    }
}

impl<W> SimSchedule<W> {
    /// A schedule with no systems.
    #[must_use]
    pub fn new() -> Self {
        Self {
            systems: Vec::new(),
        }
    }

    /// Adds a system to a stage.
    ///
    /// The systems of a stage run in the order they were added in.
    pub fn add(&mut self, stage: SimStage, system: impl FnMut(&mut W) + 'static) {
        self.systems.push((stage, Box::new(system)));
    }

    /// Runs the systems of the stages, in order.
    pub fn run(&mut self, world: &mut W) {
        for stage in SimStage::ALL {
            for (system_stage, system) in &mut self.systems {
                if *system_stage == stage {
                    system(world);
                }
            }
        }
    }

    /// How many systems there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.systems.len()
    }

    /// Whether there are no systems.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.systems.is_empty()
    }

    /// How many systems a stage has.
    #[must_use]
    pub fn len_of(&self, stage: SimStage) -> usize {
        self.systems
            .iter()
            .filter(|(system_stage, _)| *system_stage == stage)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world that remembers what ran.
    #[derive(Default)]
    struct World {
        /// What the systems wrote down.
        log: Vec<&'static str>,
    }

    #[test]
    fn the_stages_run_in_order() {
        let mut schedule: SimSchedule<World> = SimSchedule::new();
        // The systems are added out of order, and they still run in the
        // order of the stages.
        schedule.add(SimStage::Cleanup, |world: &mut World| {
            world.log.push("cleanup");
        });
        schedule.add(SimStage::Update, |world: &mut World| {
            world.log.push("update");
        });
        schedule.add(SimStage::PreUpdate, |world: &mut World| {
            world.log.push("pre_update");
        });
        schedule.add(SimStage::PostUpdate, |world: &mut World| {
            world.log.push("post_update");
        });

        let mut world = World::default();
        schedule.run(&mut world);

        assert_eq!(
            world.log,
            vec!["pre_update", "update", "post_update", "cleanup"]
        );
    }

    #[test]
    fn the_systems_of_a_stage_run_in_the_order_they_were_added() {
        let mut schedule: SimSchedule<World> = SimSchedule::new();
        schedule.add(SimStage::Update, |world: &mut World| {
            world.log.push("first");
        });
        schedule.add(SimStage::Update, |world: &mut World| {
            world.log.push("second");
        });
        schedule.add(SimStage::Update, |world: &mut World| {
            world.log.push("third");
        });

        let mut world = World::default();
        schedule.run(&mut world);

        assert_eq!(world.log, vec!["first", "second", "third"]);
    }

    #[test]
    fn the_schedule_counts_its_systems() {
        let mut schedule: SimSchedule<World> = SimSchedule::new();
        assert!(schedule.is_empty());

        schedule.add(SimStage::Update, |_: &mut World| {});
        schedule.add(SimStage::Update, |_: &mut World| {});
        schedule.add(SimStage::Cleanup, |_: &mut World| {});

        assert_eq!(schedule.len(), 3);
        assert_eq!(schedule.len_of(SimStage::Update), 2);
        assert_eq!(schedule.len_of(SimStage::Cleanup), 1);
        assert_eq!(schedule.len_of(SimStage::PreUpdate), 0);
    }

    #[test]
    fn a_schedule_with_no_systems_runs_nothing() {
        let mut schedule: SimSchedule<World> = SimSchedule::default();
        let mut world = World::default();
        schedule.run(&mut world);
        assert_eq!(world.log.len(), 0);
    }

    #[test]
    fn the_stages_are_the_four_of_them() {
        assert_eq!(SimStage::ALL.len(), 4);
        assert!(SimStage::PreUpdate < SimStage::Update);
        assert!(SimStage::Update < SimStage::PostUpdate);
        assert!(SimStage::PostUpdate < SimStage::Cleanup);
    }
}
