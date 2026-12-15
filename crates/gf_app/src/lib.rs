//! App, plugins, main loop runner, headless runner.
//!
//! Layer L5 (docs/architecture.md section 4.3).
//!
//! Owns: `App`, the `Plugin` and `PluginGroup` traits, the main loop
//! runner (winit event loop), default plugin group wiring, frame
//! scheduling and the headless runner.
//!
//! Exposes: `App::new().add_plugins(...).run()`.
//!
//! # The shape of the layer
//!
//! - [`app`] is the app: the world, the schedules, the clock and the
//!   plugins. Everything is a plugin, and the core of the app knows
//!   nothing about what plugins exist.
//! - [`stages`] is the order of the frame: the stages run in it, and
//!   each of them can be empty.
//!
//! The two halves of the app are the simulation, which runs at a fixed
//! rate and has to be the same on every machine, and the frame, which
//! runs once a frame and does not (docs/architecture.md 5.2). The
//! runner drives both: the ticks of the simulation come out of the
//! clock, and the stages of the frame run around them.
//!
//! The headless runner is the same app without a window: it runs the
//! stages that do not need one and steps the simulation with a
//! synthetic clock, which is how a test plays a game without a screen.

pub mod app;
pub mod crash;
pub mod runner;
pub mod stages;
pub mod ui_plugin;
pub mod user_config;

pub use app::{App, AppError, FrameSystem, Plugin, PluginGroup};
pub use crash::install_crash_hook;
pub use stages::FrameStage;
pub use ui_plugin::UiPlugin;
pub use user_config::{
    USER_BINDINGS_FILE, USER_SETTINGS_FILE, load_user_settings, read_settings_file,
    read_user_bindings, read_user_settings, save_user_bindings, save_user_settings,
};

pub use gf_sim::schedule::SimStage;
