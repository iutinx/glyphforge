//! Editor library: egui shell, panels, gizmos, undo/redo.
//!
//! Layer L6 (docs/architecture.md section 4.3).
//!
//! Owns: the egui/eframe application shell, docking, panels, gizmos,
//! selection, the undo/redo command stack, play-in-editor, editor settings
//! and project manifest handling.
//!
//! Must not: be depended on by anything except editor binaries.
