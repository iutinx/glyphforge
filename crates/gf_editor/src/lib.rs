//! Editor library: egui shell, panels, gizmos, undo/redo.
//!
//! Layer L6 (`docs/architecture.md` section 4.3).
//!
//! Owns: the in-tree `wgpu 31.0.1` `egui` painter (Spike S5, ADR 0007),
//! docking, panels, gizmos, selection, the undo/redo command stack,
//! editor settings, and the standalone data-only editor binary.
//!
//! Must not: be depended on by anything except editor binaries (or `sandbox`
//! behind `--features editor` per ADR 0007).

pub mod command;
pub mod console;
pub mod error;
pub mod renderer;

pub use command::{
    CommandStack, EditMaterialCmd, EditorCommand, EditorCommandCtx, SetComponentFieldCmd,
    SetGlyphizeSettingsCmd, SetGraphicsSettingsCmd,
};
pub use console::{ConsoleActions, ConsolePanel, ConsoleRegistry};
pub use error::EditorError;
pub use renderer::EguiWgpuRenderer;
