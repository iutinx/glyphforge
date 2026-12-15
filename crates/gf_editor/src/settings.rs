//! Persistent user-level editor settings and dock layout (`docs/architecture.md` §13.11).

use std::path::PathBuf;

use egui_dock::{DockState, NodeIndex};
use gf_assets::{Versioned, read_versioned};
use gf_platform::dirs::UserDirs;
use gf_platform::fs::UserDirKind;
use serde::{Deserialize, Serialize};

use crate::viewport::EditorViewMode;

/// Current version of [`EditorSettingsFile`].
pub const EDITOR_SETTINGS_VERSION: u32 = 1;

/// Dockable panel tabs in the M7 editor shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PanelTab {
    /// Entity & camera tree.
    Hierarchy,
    /// Live offscreen 2.5D/glyphized viewport.
    SceneView,
    /// Reflected component inspector.
    Inspector,
    /// Live glyphize + graphics settings tuner.
    GlyphizeTuner,
    /// Font atlas glyph browser.
    GlyphPicker,
    /// Live glyph material editor & test strip.
    MaterialEditor,
    /// Single-cell statistics & candidate score breakdown.
    CellInspector,
    /// `tracing` log viewer & command prompt.
    Console,
    /// CPU/GPU frame & pass timing profiler.
    Profiler,
    /// WCAG UI readability checker.
    Readability,
    /// Play-in-Editor replay recording & determinism scrubber.
    Replay,
    /// The project file, and the build of the project.
    Project,
    /// The files of the project, and the import of new ones.
    Assets,
    /// The prefabs of the project.
    Prefabs,
}

impl PanelTab {
    /// Human-readable tab title.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Hierarchy => "Hierarchy",
            Self::SceneView => "Scene View",
            Self::Inspector => "Inspector",
            Self::GlyphizeTuner => "Glyphize Tuner",
            Self::GlyphPicker => "Glyph Picker",
            Self::MaterialEditor => "Material Editor",
            Self::CellInspector => "Cell Inspector",
            Self::Console => "Console",
            Self::Profiler => "Profiler",
            Self::Readability => "Readability",
            Self::Replay => "Replay",
            Self::Project => "Project",
            Self::Assets => "Assets",
            Self::Prefabs => "Prefabs",
        }
    }
}

/// Persisted user-level editor settings (`version: 1` RON).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettingsFile {
    /// Schema version.
    pub version: u32,
    /// Last window width in logical points.
    pub window_width: f32,
    /// Last window height in logical points.
    pub window_height: f32,
    /// Active scene view mode.
    pub view_mode: EditorViewMode,
    /// Whether the cell grid overlay is enabled.
    pub show_grid: bool,
    /// Saved dock layout.
    pub dock_state: DockState<PanelTab>,
}

impl Default for EditorSettingsFile {
    fn default() -> Self {
        Self {
            version: EDITOR_SETTINGS_VERSION,
            window_width: 1440.0,
            window_height: 900.0,
            view_mode: EditorViewMode::FinalPicture,
            show_grid: false,
            dock_state: default_dock_state(),
        }
    }
}

impl Versioned for EditorSettingsFile {
    const VERSION: u32 = EDITOR_SETTINGS_VERSION;
}

/// Default 4-zone Unity-like dock layout (`docs/architecture.md` §13.4).
#[must_use]
pub fn default_dock_state() -> DockState<PanelTab> {
    let mut state = DockState::new(vec![PanelTab::SceneView]);
    let surface = state.main_surface_mut();
    let [_center, _left] = surface.split_left(NodeIndex::root(), 0.18, vec![PanelTab::Hierarchy]);
    let [center, _right] = surface.split_right(
        NodeIndex::root(),
        0.72,
        vec![
            PanelTab::Inspector,
            PanelTab::GlyphizeTuner,
            PanelTab::MaterialEditor,
            PanelTab::GlyphPicker,
        ],
    );
    let [_center_top, _bottom] = surface.split_below(
        center,
        0.72,
        vec![
            PanelTab::Console,
            PanelTab::Profiler,
            PanelTab::CellInspector,
            PanelTab::Readability,
            PanelTab::Replay,
            PanelTab::Project,
            PanelTab::Assets,
            PanelTab::Prefabs,
        ],
    );
    state
}

/// Resolves the user-level editor settings file path via [`UserDirs`].
#[must_use]
pub fn editor_settings_path() -> Option<PathBuf> {
    UserDirs::new("Glyphforge")?
        .dir(UserDirKind::Config)
        .map(|dir| dir.join("editor_settings.ron"))
}

/// Loads user editor settings, failing soft to defaults on missing or invalid files.
#[must_use]
pub fn load_editor_settings() -> EditorSettingsFile {
    let Some(path) = editor_settings_path() else {
        return EditorSettingsFile::default();
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return EditorSettingsFile::default();
    };
    match read_versioned::<EditorSettingsFile>(&bytes, &path, &[], false, &[]) {
        Ok(settings) => settings,
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "failed to load editor settings; using defaults");
            EditorSettingsFile::default()
        }
    }
}

/// Saves user editor settings atomically with LF line endings.
pub fn save_editor_settings(settings: &EditorSettingsFile) {
    let Some(path) = editor_settings_path() else {
        return;
    };
    if let Err(error) = write_ron_atomic(&path, settings) {
        tracing::warn!(%error, path = %path.display(), "failed to save editor settings");
    }
}

/// Writes any `serde::Serialize` value as pretty LF-normalized RON atomically
/// (`<file>.tmp` + rename) so `notify` watchers never observe partial writes.
///
/// # Errors
///
/// Returns an error string if serialization, directory creation, or rename fails.
pub fn write_ron_atomic<T: Serialize>(path: &std::path::Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    }
    let pretty = ron::ser::PrettyConfig::new()
        .struct_names(false)
        .separate_tuple_members(true)
        .new_line("\n");
    let mut text = ron::ser::to_string_pretty(value, pretty)
        .map_err(|e| format!("RON serialize failed: {e}"))?;
    text = text.replace("\r\n", "\n");
    if !text.ends_with('\n') {
        text.push('\n');
    }
    let tmp = path.with_extension("ron.tmp");
    std::fs::write(&tmp, text.as_bytes()).map_err(|e| format!("write tmp failed: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename failed: {e}"))?;
    Ok(())
}
