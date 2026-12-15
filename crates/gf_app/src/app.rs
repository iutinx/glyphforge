//! The app and the plugins.
//!
//! Everything is a plugin (docs/architecture.md 5.1). The core of the
//! app knows nothing about what plugins exist: it holds the world, the
//! schedules and the clock, and it runs the stages.

use std::time::Instant;

use gf_assets::AssetServer;
use gf_input::Actions;
use gf_platform::config::FullscreenMode;
use gf_platform::window::{NativeWindowHandle, WindowState};
use gf_sim::clock::{MAX_SIM_STEPS_PER_FRAME, SimClock};
use gf_sim::schedule::SimStage;
use gf_world::ecs::{Resource, World};
use gf_world::schedule::WorldSchedule;

use crate::stages::FrameStage;

/// A system of the frame: something that runs in a stage.
pub type FrameSystem = Box<dyn FnMut(&mut App)>;

/// A plugin: something that adds to the app.
pub trait Plugin: Send + Sync {
    /// The name of the plugin.
    ///
    /// The name is what the other plugins ask for when they say they
    /// need it.
    fn name(&self) -> &'static str;

    /// What the plugin adds to the app.
    ///
    /// The plugin may only use the registration API of the app. It never
    /// reaches into another plugin's parts: the plugins talk to each
    /// other through events and resources (docs/architecture.md 5.1).
    fn build(&self, app: &mut App);

    /// The plugins this one needs.
    ///
    /// The app says so, clearly, when one of them is missing.
    fn requires(&self) -> &'static [&'static str] {
        &[]
    }
}

impl Plugin for Box<dyn Plugin> {
    fn name(&self) -> &'static str {
        (**self).name()
    }

    fn build(&self, app: &mut App) {
        (**self).build(app);
    }

    fn requires(&self) -> &'static [&'static str] {
        (**self).requires()
    }
}

/// A group of plugins.
pub trait PluginGroup {
    /// The plugins of the group.
    fn plugins(self) -> Vec<Box<dyn Plugin>>;
}

/// What can go wrong when the app is put together.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AppError {
    /// A plugin needs another one that is not there.
    #[error("the plugin `{plugin}` needs the plugin `{missing}`")]
    MissingPlugin {
        /// The plugin that needs it.
        plugin: String,
        /// The plugin that is not there.
        missing: String,
    },

    /// The platform could not be started.
    #[error("the platform could not be started: {0}")]
    Platform(String),

    /// A stage of the frame failed.
    #[error("the stage `{stage}` failed: {message}")]
    Stage {
        /// The stage that failed.
        stage: &'static str,
        /// The message of the failure.
        message: String,
    },
}

/// The app: the world, the schedules, the clock and the plugins.
pub struct App {
    /// The world of the simulation.
    world: World,
    /// The schedule of the simulation.
    schedule: WorldSchedule,
    /// The clock of the simulation.
    clock: SimClock,
    /// The allocator of the identities of the entities.
    identities: gf_sim::ids::SimIdAllocator,
    /// The systems of the stages of the frame.
    frame: Vec<(FrameStage, FrameSystem)>,
    /// The names of the plugins that are in the app.
    plugins: Vec<String>,
    /// The files of the assets.
    assets: AssetServer,
    /// The actions of the player.
    input: Actions,
    /// When the last frame was.
    last_frame: Instant,
    /// The state of the window.
    window_state: WindowState,
    /// The handle of the window, when there is one.
    window_handle: Option<NativeWindowHandle>,
    /// A fullscreen mode a plugin asked for, not yet applied.
    fullscreen_request: Option<FullscreenMode>,
    /// The last raw event of the frame: what a screen that rebinds an
    /// action reads (docs/architecture.md 12.1).
    last_raw_event: Option<gf_platform::events::RawInputEvent>,
    /// The problem the app ran into, if any.
    error: Option<AppError>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    /// An app with nothing in it.
    ///
    /// The app comes with one system of its own: the one of the
    /// `SimDriver` stage, which runs as many ticks of the simulation as
    /// the clock allows (docs/architecture.md 5.3). The stages of the
    /// frame that a game adds run after it.
    #[must_use]
    pub fn new() -> Self {
        let mut app = Self {
            world: World::new(),
            schedule: WorldSchedule::new(),
            clock: SimClock::new(),
            identities: gf_sim::ids::SimIdAllocator::new(),
            frame: Vec::new(),
            plugins: Vec::new(),
            assets: AssetServer::new(),
            input: Actions::new(gf_input::ActionMap::new()),
            last_frame: Instant::now(),
            window_state: WindowState::default(),
            window_handle: None,
            fullscreen_request: None,
            last_raw_event: None,
            error: None,
        };
        app.insert_resource(gf_world::TypeRegistry::with_core_components());
        app.add_frame_system(FrameStage::SimDriver, |app| {
            let delta = app.frame_delta();
            app.run_sim(delta);
        });
        app
    }

    /// Adds a plugin.
    ///
    /// A plugin that needs another one which is not there is remembered,
    /// and the app says so when it runs.
    // The plugin is borrowed, not consumed: a plugin builds itself into
    // the app and the app keeps its name.
    #[allow(clippy::needless_pass_by_value)]
    pub fn add_plugin(&mut self, plugin: impl Plugin + 'static) -> &mut Self {
        let name = plugin.name();
        for needed in plugin.requires() {
            if !self.plugins.iter().any(|known| known == needed) {
                self.error = Some(AppError::MissingPlugin {
                    plugin: name.to_owned(),
                    missing: (*needed).to_owned(),
                });
            }
        }
        plugin.build(self);
        self.plugins.push(name.to_owned());
        self
    }

    /// Adds a group of plugins.
    pub fn add_plugins(&mut self, group: impl PluginGroup) -> &mut Self {
        for plugin in group.plugins() {
            self.add_plugin(plugin);
        }
        self
    }

    /// The names of the plugins that are in the app.
    #[must_use]
    pub fn plugins(&self) -> &[String] {
        &self.plugins
    }

    /// Adds a system to a stage of the simulation.
    pub fn add_sim_system<M>(
        &mut self,
        stage: SimStage,
        system: impl gf_world::ecs::IntoScheduleConfigs<gf_world::ecs::ScheduleSystem, M>,
    ) -> &mut Self {
        self.schedule.add(stage, system);
        self
    }

    /// Adds a system to a stage of the frame.
    pub fn add_frame_system(
        &mut self,
        stage: FrameStage,
        system: impl FnMut(&mut App) + 'static,
    ) -> &mut Self {
        self.frame.push((stage, Box::new(system)));
        self
    }

    /// Puts a resource in the world.
    pub fn insert_resource<R: Resource>(&mut self, resource: R) -> &mut Self {
        self.world.insert_resource(resource);
        self
    }

    /// Registers a reflected component type in [`gf_world::TypeRegistry`]
    /// for editor inspection and serialization (`docs/architecture.md` 5.1).
    pub fn register_component<
        C: gf_world::ecs::Component<Mutability = gf_world::ecs::Mutable> + gf_reflect::Reflect,
    >(
        &mut self,
    ) -> &mut Self {
        if !self.world.contains_resource::<gf_world::TypeRegistry>() {
            self.world
                .insert_resource(gf_world::TypeRegistry::with_core_components());
        }
        self.world
            .resource_mut::<gf_world::TypeRegistry>()
            .register_component::<C>();
        self
    }

    /// The world of the simulation.
    #[must_use]
    pub fn world(&self) -> &World {
        &self.world
    }

    /// The world of the simulation, to change it.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// Spawns a thing with a fresh identity.
    ///
    /// The identity is handed out by the allocator of the simulation, so
    /// that it is never reused within a run (docs/architecture.md 6.7).
    pub fn spawn(&mut self, thing: impl gf_world::ecs::Bundle) -> gf_world::ecs::Entity {
        let identity = gf_world::components::Identity(self.identities.allocate());
        self.world.spawn((identity, thing)).id()
    }

    /// The files of the assets.
    #[must_use]
    pub fn assets(&self) -> &AssetServer {
        &self.assets
    }

    /// The files of the assets, to change them.
    pub fn assets_mut(&mut self) -> &mut AssetServer {
        &mut self.assets
    }

    /// Replaces the app's [`AssetServer`] (e.g. with one backed by a packed `.gfpack` archive).
    pub fn set_assets(&mut self, assets: AssetServer) {
        self.assets = assets;
    }

    /// The actions of the player.
    #[must_use]
    pub fn input(&self) -> &Actions {
        &self.input
    }

    /// The actions of the player, to change them.
    pub fn input_mut(&mut self) -> &mut Actions {
        &mut self.input
    }

    /// Replaces the actions of the player.
    ///
    /// A plugin that loads a bindings file builds the actions from it
    /// and hands them to the app here: the app starts with an empty
    /// map, because only a game knows what its actions are.
    pub fn set_input(&mut self, input: Actions) {
        self.input = input;
    }

    /// The clock of the simulation.
    #[must_use]
    pub fn clock(&self) -> &SimClock {
        &self.clock
    }

    /// The state of the window.
    #[must_use]
    pub fn window_state(&self) -> &WindowState {
        &self.window_state
    }

    /// Remembers the state of the window.
    pub fn set_window_state(&mut self, state: WindowState) {
        self.window_state = state;
    }

    /// The handle of the window, when there is one.
    #[must_use]
    pub fn window_handle(&self) -> Option<&NativeWindowHandle> {
        self.window_handle.as_ref()
    }

    /// Remembers the handle of the window.
    pub fn set_window_handle(&mut self, handle: Option<NativeWindowHandle>) {
        self.window_handle = handle;
    }

    /// Asks for the window to change its fullscreen mode.
    ///
    /// The request is applied by the runner at the top of the next frame,
    /// where the window lives; a headless run has no window and drops it.
    /// The last raw event of the frame, when there was one.
    ///
    /// The actions of the frame are what a game reads, and the raw event is
    /// what a screen that *binds* an action reads: the key the player
    /// pressed is not an action yet (docs/architecture.md 12.1).
    #[must_use]
    pub fn last_raw_event(&self) -> Option<&gf_platform::events::RawInputEvent> {
        self.last_raw_event.as_ref()
    }

    /// Keeps the last raw event of the frame.
    pub fn remember_raw_event(&mut self, event: gf_platform::events::RawInputEvent) {
        self.last_raw_event = Some(event);
    }

    /// Asks the runner for a fullscreen mode, applied where the window
    /// lives (docs/architecture.md 12.4).
    pub fn request_fullscreen(&mut self, mode: FullscreenMode) {
        self.fullscreen_request = Some(mode);
    }

    /// Takes the fullscreen request a plugin left, if there is one.
    pub fn take_fullscreen_request(&mut self) -> Option<FullscreenMode> {
        self.fullscreen_request.take()
    }

    /// The problem the app ran into, if any.
    #[must_use]
    pub fn error(&self) -> Option<&AppError> {
        self.error.as_ref()
    }

    /// A stage of the frame failed.
    ///
    /// The runner says so and stops the app after the frame. The first
    /// failure wins: the later ones are symptoms, not causes.
    pub fn fail_stage(&mut self, stage: FrameStage, message: impl Into<String>) {
        if self.error.is_none() {
            self.error = Some(AppError::Stage {
                stage: stage.name(),
                message: message.into(),
            });
        }
    }

    /// Runs the systems of a stage of the frame.
    pub fn run_stage(&mut self, stage: FrameStage) {
        // The systems are taken out of the app for the moment, because a
        // system needs the app while it runs.
        let mut systems = std::mem::take(&mut self.frame);
        for (system_stage, system) in &mut systems {
            if *system_stage == stage {
                system(self);
            }
        }
        // Whatever was added while the stage ran goes after the systems
        // that were already there.
        let added = std::mem::take(&mut self.frame);
        self.frame = systems;
        self.frame.extend(added);
    }

    /// Runs one tick of the simulation.
    ///
    /// The input of the tick goes into the world before the systems run,
    /// so that every system of the tick sees the same input. Where
    /// everything is, is recorded before the systems run too, so that
    /// the frame can be drawn between the last two ticks
    /// (docs/architecture.md 8.10).
    pub fn sim_tick(&mut self) {
        let tick = self.clock.tick();
        let actions = self.input.frame();
        let input = gf_world::components::TickInput(gf_sim::input::SimInput {
            tick,
            actions,
            commands: Vec::new(),
        });
        self.world.insert_resource(input);
        gf_world::record_previous_transforms(&mut self.world);
        self.schedule.run(&mut self.world);
        self.clock.consume_step();
    }

    /// Runs one tick with an input, which is what a replay does.
    pub fn sim_tick_with(&mut self, input: gf_sim::input::SimInput) {
        self.world
            .insert_resource(gf_world::components::TickInput(input));
        gf_world::record_previous_transforms(&mut self.world);
        self.schedule.run(&mut self.world);
        self.clock.consume_step();
    }

    /// Runs as many ticks as the clock allows.
    ///
    /// The number of ticks is capped, so that one slow frame cannot make
    /// the simulation spiral (docs/architecture.md 5.3).
    pub fn run_sim(&mut self, delta: f64) {
        self.clock.accumulate(delta);
        let mut steps = 0;
        while self.clock.can_step() && steps < MAX_SIM_STEPS_PER_FRAME {
            self.sim_tick();
            steps += 1;
        }
    }

    /// Runs the app without a window, for a number of ticks.
    ///
    /// The stages of the window are left out: there is no window, no
    /// render and no present (docs/architecture.md 5.3). The clock is
    /// synthetic: the ticks come at the rate of the simulation.
    ///
    /// # Errors
    ///
    /// Returns an error when a plugin is missing something, or when a
    /// stage of the frame fails.
    pub fn run_headless(&mut self, ticks: u64) -> Result<(), AppError> {
        for _ in 0..ticks {
            for stage in [
                FrameStage::First,
                FrameStage::Input,
                FrameStage::PreRender,
                FrameStage::Extract,
                FrameStage::Last,
            ] {
                self.run_stage(stage);
                if let Some(error) = self.error() {
                    return Err(clone_error(error));
                }
            }
            self.sim_tick();
        }
        Ok(())
    }

    /// The time since the last frame, in seconds.
    pub fn frame_delta(&mut self) -> f64 {
        let now = Instant::now();
        let delta = now.duration_since(self.last_frame).as_secs_f64();
        self.last_frame = now;
        delta
    }
}

/// A copy of an error.
pub(crate) fn clone_error(error: &AppError) -> AppError {
    match error {
        AppError::MissingPlugin { plugin, missing } => AppError::MissingPlugin {
            plugin: plugin.clone(),
            missing: missing.clone(),
        },
        AppError::Platform(message) => AppError::Platform(message.clone()),
        AppError::Stage { stage, message } => AppError::Stage {
            stage,
            message: message.clone(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use gf_world::ecs::Stored;

    /// A plugin that puts a resource in the world.
    struct Marks;

    impl Plugin for Marks {
        fn name(&self) -> &'static str {
            "marks"
        }

        fn build(&self, app: &mut App) {
            app.insert_resource(Stored(Mark(7)));
        }
    }

    /// A plugin that needs another one.
    struct Needs;

    impl Plugin for Needs {
        fn name(&self) -> &'static str {
            "needs"
        }

        fn requires(&self) -> &'static [&'static str] {
            &["marks"]
        }

        fn build(&self, _app: &mut App) {}
    }

    /// A resource with a number in it.
    #[derive(Debug, Default, PartialEq, Eq)]
    struct Mark(u32);

    #[test]
    fn a_plugin_puts_its_parts_in_the_app() {
        let mut app = App::new();
        app.add_plugin(Marks);

        assert_eq!(app.world().resource::<Stored<Mark>>().0, Mark(7));
        assert_eq!(app.plugins(), ["marks"]);
    }

    #[test]
    fn a_plugin_that_needs_another_one_says_so() {
        let mut app = App::new();
        app.add_plugin(Needs);

        let error = app.error().expect("the app knows");
        assert!(matches!(error, AppError::MissingPlugin { .. }));
    }

    #[test]
    fn a_plugin_that_needs_nothing_has_no_problem() {
        let mut app = App::new();
        app.add_plugin(Marks);
        assert!(app.error().is_none());
    }

    #[test]
    fn the_headless_runner_runs_the_ticks_it_is_given() {
        use gf_world::ecs::ResMut;

        #[derive(Debug, Default, PartialEq, Eq)]
        struct Ticks(u32);

        fn count(mut ticks: ResMut<Stored<Ticks>>) {
            ticks.0.0 += 1;
        }

        let mut app = App::new();
        app.insert_resource(Stored(Ticks::default()));
        app.add_sim_system(SimStage::Update, count);

        app.run_headless(5).expect("the app runs");
        assert_eq!(app.world().resource::<Stored<Ticks>>().0, Ticks(5));
    }

    #[test]
    fn the_headless_runner_says_when_a_plugin_is_missing() {
        let mut app = App::new();
        app.add_plugin(Needs);
        assert!(app.run_headless(1).is_err());
    }

    #[test]
    fn the_stages_of_the_frame_run_in_order() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let log = Rc::new(RefCell::new(Vec::new()));
        let first = Rc::clone(&log);
        let last = Rc::clone(&log);

        let mut app = App::new();
        app.add_frame_system(FrameStage::First, move |_app| {
            first.borrow_mut().push("first");
        });
        app.add_frame_system(FrameStage::Last, move |_app| {
            last.borrow_mut().push("last");
        });

        app.run_stage(FrameStage::First);
        app.run_stage(FrameStage::Last);
        assert_eq!(*log.borrow(), vec!["first", "last"]);
    }

    #[test]
    fn the_sim_driver_runs_the_ticks_of_the_clock() {
        use gf_world::ecs::ResMut;

        #[derive(Debug, Default, PartialEq, Eq)]
        struct Ticks(u32);

        fn count(mut ticks: ResMut<Stored<Ticks>>) {
            ticks.0.0 += 1;
        }

        let mut app = App::new();
        app.insert_resource(Stored(Ticks::default()));
        app.add_sim_system(SimStage::Update, count);

        // The clock of the app is real: a tick needs a sixtieth of a
        // second, so the test waits for one before it asks for the
        // ticks. The built-in system of the stage does the stepping.
        // How many ticks fit in the wait depends on the machine, so the
        // test asks for at least one, and not for one exactly.
        std::thread::sleep(std::time::Duration::from_millis(20));
        app.run_stage(FrameStage::SimDriver);

        assert_ne!(app.world().resource::<Stored<Ticks>>().0, Ticks(0));
    }

    #[test]
    fn a_stage_that_fails_stops_the_app() {
        let mut app = App::new();
        app.add_frame_system(FrameStage::Render, |app| {
            app.fail_stage(FrameStage::Render, "no gpu");
        });

        app.run_stage(FrameStage::Render);

        let error = app.error().expect("the app knows");
        assert!(matches!(
            error,
            AppError::Stage {
                stage: "render",
                ..
            }
        ));
    }

    #[test]
    fn the_first_failure_wins() {
        let mut app = App::new();
        app.fail_stage(FrameStage::Render, "the first");
        app.fail_stage(FrameStage::Last, "the second");

        assert!(matches!(
            app.error(),
            Some(AppError::Stage { message, .. }) if message == "the first"
        ));
    }

    #[test]
    fn the_input_of_the_app_is_replaced() {
        let mut app = App::new();
        assert!(app.input().map().is_empty());

        let mut map = gf_input::ActionMap::new();
        map.add(gf_input::Action::button("up"));
        app.set_input(gf_input::Actions::new(map));

        assert_eq!(app.input().map().id_of("up"), Some(1));
    }

    #[test]
    fn the_record_of_the_tick_is_what_the_tick_started_with() {
        use gf_core::fixed::Vec2Fx;
        use gf_world::components::{PreviousTransform, Transform25};
        use gf_world::ecs::Query;

        fn walk(mut things: Query<&mut Transform25>) {
            for mut thing in &mut things {
                thing.position.x += 256;
            }
        }

        let mut app = App::new();
        let thing = app.spawn(Transform25::at(Vec2Fx::new(0, 0)));
        app.add_sim_system(SimStage::Update, walk);

        app.sim_tick();

        let current = app
            .world()
            .get::<Transform25>(thing)
            .expect("the thing is there");
        assert_eq!(current.position.x, 256, "the tick moved the thing");
        let previous = app
            .world()
            .get::<PreviousTransform>(thing)
            .expect("the thing is recorded");
        assert_eq!(previous.0.position.x, 0, "the record is the boundary");
    }

    #[test]
    fn the_tick_of_a_replay_records_the_previous_transform_too() {
        use gf_core::fixed::Vec2Fx;
        use gf_world::components::PreviousTransform;
        use gf_world::components::Transform25;

        let mut app = App::new();
        let thing = app.spawn(Transform25::at(Vec2Fx::new(0, 0)));

        let tick = app.clock().tick();
        app.sim_tick_with(gf_sim::input::SimInput {
            tick,
            actions: gf_sim::input::ActionFrame::new(),
            commands: Vec::new(),
        });

        let previous = app
            .world()
            .get::<PreviousTransform>(thing)
            .expect("the thing is recorded");
        assert_eq!(previous.0.position, Vec2Fx::new(0, 0));
    }
}
