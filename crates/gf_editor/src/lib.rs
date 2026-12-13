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
pub mod panels;
pub mod profiler;
pub mod renderer;
pub mod settings;
pub mod shell;
pub mod viewport;

pub use command::{
    CommandStack, EditMaterialCmd, EditorCommand, EditorCommandCtx, SetComponentFieldCmd,
    SetGlyphizeSettingsCmd, SetGraphicsSettingsCmd,
};
pub use console::{ConsoleActions, ConsolePanel, ConsoleRegistry};
pub use error::EditorError;
pub use panels::cell_inspector::cell_inspector_ui;
pub use panels::glyph_picker::{GlyphBlockFilter, GlyphPickerPanel};
pub use panels::hierarchy::HierarchyPanel;
pub use panels::inspector::inspector_ui;
pub use panels::material_editor::MaterialEditorPanel;
pub use panels::readability::{ReadabilityPanel, WorstCaseBackground};
pub use panels::tuner::{GLYPHIZE_PRESET_VERSION, GlyphizePresetFile, GlyphizeTunerPanel};
pub use profiler::ProfilerPanel;
pub use renderer::EguiWgpuRenderer;
pub use settings::{
    EDITOR_SETTINGS_VERSION, EditorSettingsFile, PanelTab, default_dock_state,
    load_editor_settings, save_editor_settings, write_ron_atomic,
};
pub use shell::{EditorApp, EditorState, run_headless_editor_frame};
pub use viewport::{CellInspectPayload, EditorSceneHost, EditorViewMode, SceneViewportPanel};
pub use wgpu::TextureView;
