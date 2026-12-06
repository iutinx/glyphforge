//! App, plugins, main loop runner, headless runner.
//!
//! Layer L5 (docs/architecture.md section 4.3).
//!
//! Owns: `App`, the `Plugin` and `PluginGroup` traits, the main loop runner
//! (winit event loop), default plugin group wiring, frame scheduling and the
//! headless runner.
//!
//! Exposes: `App::new().add_plugins(...).run()`.
