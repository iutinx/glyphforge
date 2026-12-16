//! Fisch: a 3D-model ASCII fishing game on Glyphforge.
//!
//! The plan is `docs/new-plan.md`: fixed-angle meshes, an ARPG camera at a
//! pitch of 52 degrees, and water that shades what is below the surface. F1
//! is the scaffold — the crate, the title and the dock, one biome, the
//! camera preset, tiles and a placeholder sprite. The meshes arrive in F3
//! and the water in F5.

pub mod plugin;
pub mod sim;
pub mod ui;

pub use plugin::FischPlugin;
pub use sim::{FischMode, FischSim, actions};
pub use ui::{build_ui_tree, render_fisch_ui, verify_all_screens_readability};
