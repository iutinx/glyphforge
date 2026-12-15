//! The project file (`project.ron`): what a game is made of.
//!
//! Layer L1 (docs/architecture.md 4.3). The project file is not an asset
//! of the game: it is the manifest the tools and the editor read before
//! they know what the game is — its name, the version of the engine it
//! was made with, the scene it starts in, how big a cell of each of its
//! layers is, and how its window opens (docs/architecture.md 13.10).
//!
//! It is read through the same versioned reader as the other data files,
//! so a project made with an older engine migrates instead of failing, and
//! a project made with a newer one is refused by name (docs/architecture.md
//! 11.3). The loader of it lives here too, so a game can load its own
//! project file through the asset server like any other data file.

use std::any::Any;
use std::path::Path;

use serde::{Deserialize, Serialize};

use gf_core::glam::UVec2;

use crate::error::AssetError;
use crate::loader::{AssetLoader, FileSource};
use crate::version::{Migration, Versioned, read_versioned};

/// The version of the format of the project file.
pub const PROJECT_FILE_VERSION: u32 = 1;

/// The migrations of the project file.
///
/// The chain is empty at version 1: there is no older version to read. A
/// step goes here when the format changes, and a project of a version the
/// engine does not know is refused rather than guessed at.
pub const PROJECT_MIGRATIONS: &[Migration] = &[];

/// The project file: the manifest of a game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectFile {
    /// The version of the format.
    pub version: u32,
    /// The name of the game.
    pub name: String,
    /// The version of the engine the project was made with.
    pub engine_version: String,
    /// The scene the game starts in, relative to the asset root.
    pub startup_scene: String,
    /// How big a cell of each layer is.
    pub layers: LayerConfig,
    /// How the window of the game opens.
    pub platform: PlatformConfig,
}

impl Default for ProjectFile {
    /// A project with nothing said about it, of the version the engine
    /// writes.
    fn default() -> Self {
        Self {
            version: PROJECT_FILE_VERSION,
            name: String::new(),
            engine_version: String::new(),
            startup_scene: String::new(),
            layers: LayerConfig::default(),
            platform: PlatformConfig::default(),
        }
    }
}

impl Versioned for ProjectFile {
    const VERSION: u32 = PROJECT_FILE_VERSION;
}

impl ProjectFile {
    /// A starter project with the given name: the engine's version, the
    /// defaults of the layers and the window, and the scene `gf_cli new`
    /// writes beside it.
    #[must_use]
    pub fn starter(name: impl Into<String>) -> Self {
        Self {
            version: PROJECT_FILE_VERSION,
            name: name.into(),
            engine_version: env!("CARGO_PKG_VERSION").to_owned(),
            startup_scene: "scenes/main.scene.ron".to_owned(),
            layers: LayerConfig::default(),
            platform: PlatformConfig::default(),
        }
    }

    /// Whether this project was made with another version of the engine
    /// than the one that is reading it.
    ///
    /// The comparison is the text of the two versions, so a project made
    /// with `0.1.0` and read by `0.1.1` is a mismatch, which is what the
    /// editor reports before it offers to migrate the project.
    #[must_use]
    pub fn is_of_another_engine(&self) -> bool {
        self.engine_version != env!("CARGO_PKG_VERSION")
    }
}

/// How big a cell of each layer is.
///
/// The sizes are in logical points (docs/architecture.md 8.7): the runner
/// multiplies them by the scale factor of the window, and the remainder
/// of the window becomes the border of the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerConfig {
    /// The cell size of the world layer.
    pub world_cell_px: UVec2,
    /// The cell size of the UI layer. The UI layer keeps its text
    /// readable on a small window, so its cells are the larger ones.
    pub ui_cell_px: UVec2,
}

impl Default for LayerConfig {
    /// The sizes the engine's own games use: 6x12 for the world, 10x20
    /// for the UI (docs/architecture.md appendix F).
    fn default() -> Self {
        Self {
            world_cell_px: UVec2::new(6, 12),
            ui_cell_px: UVec2::new(10, 20),
        }
    }
}

/// How the window of the game opens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlatformConfig {
    /// The window width, in logical points.
    pub window_width: u32,
    /// The window height, in logical points.
    pub window_height: u32,
    /// Whether the game starts fullscreen.
    pub fullscreen: bool,
}

impl Default for PlatformConfig {
    fn default() -> Self {
        Self {
            window_width: 1280,
            window_height: 720,
            fullscreen: false,
        }
    }
}

/// Reads a project file.
///
/// A file that does not say its name or its startup scene is not a
/// project, and is refused as such rather than read as an empty one.
///
/// # Errors
///
/// Returns an error when the file is not RON, when its version is newer
/// than the one the engine knows, when there is no step in the chain for
/// its version, or when a field the engine does not know is found and
/// `strict` is set.
pub fn read_project(bytes: &[u8], path: &Path, strict: bool) -> Result<ProjectFile, AssetError> {
    read_versioned(
        bytes,
        path,
        PROJECT_MIGRATIONS,
        strict,
        &["name", "startup_scene"],
    )
}

/// Writes a project file: UTF-8, LF, the fields of the version in order.
///
/// # Errors
///
/// Returns an error when the project cannot be encoded, or when the file
/// cannot be written.
pub fn write_project(project: &ProjectFile, path: &Path) -> Result<(), AssetError> {
    let text = ron::ser::to_string_pretty(project, ron::ser::PrettyConfig::default()).map_err(
        |error| AssetError::Parse {
            path: path.to_path_buf(),
            message: error.to_string(),
        },
    )?;
    std::fs::write(path, text).map_err(|error| AssetError::Io {
        path: path.to_path_buf(),
        message: error.to_string(),
    })
}

/// The loader of a project file, so that a game can load its own project
/// through the asset server and have it hot-reload with the rest.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProjectLoader;

impl AssetLoader for ProjectLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let project = read_project(bytes, path, files.is_strict())?;
        Ok(Box::new(project))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project file of the current version.
    const PROJECT: &str = r#"(
    version: 1,
    name: "ruins_outpost",
    engine_version: "0.1.0",
    startup_scene: "scenes/main.scene.ron",
    layers: (world_cell_px: (6, 12), ui_cell_px: (10, 20)),
    platform: (window_width: 1280, window_height: 720, fullscreen: false),
)"#;

    #[test]
    fn a_project_file_is_read() {
        let project = read_project(PROJECT.as_bytes(), Path::new("project.ron"), false)
            .expect("the project is read");
        assert_eq!(project.name, "ruins_outpost");
        assert_eq!(project.startup_scene, "scenes/main.scene.ron");
        assert_eq!(project.layers.world_cell_px, UVec2::new(6, 12));
        assert_eq!(project.platform.window_width, 1280);
    }

    #[test]
    fn a_project_without_a_startup_scene_is_not_a_project() {
        let text = r#"(version: 1, name: "ruins_outpost")"#;
        let error = read_project(text.as_bytes(), Path::new("project.ron"), false)
            .expect_err("the file is not a project");
        assert!(
            error.to_string().contains("not of this kind"),
            "the refusal says what is missing: {error}"
        );
    }

    #[test]
    fn a_project_of_a_newer_version_is_refused() {
        let text = r#"(version: 7, name: "ruins_outpost", startup_scene: "main.scene.ron")"#;
        let error = read_project(text.as_bytes(), Path::new("project.ron"), false)
            .expect_err("the version is too new");
        assert!(matches!(error, AssetError::Version { found: 7, .. }));
    }

    #[test]
    fn the_layers_and_the_window_default_when_they_are_not_said() {
        let text = r#"(version: 1, name: "ruins_outpost", startup_scene: "main.scene.ron")"#;
        let project = read_project(text.as_bytes(), Path::new("project.ron"), false)
            .expect("the project is read");
        assert_eq!(project.layers, LayerConfig::default());
        assert_eq!(project.platform, PlatformConfig::default());
    }

    #[test]
    fn a_starter_project_round_trips() {
        let starter = ProjectFile::starter("my_game");
        assert_eq!(starter.version, PROJECT_FILE_VERSION);
        assert_eq!(starter.name, "my_game");
        assert_eq!(starter.startup_scene, "scenes/main.scene.ron");
        assert_eq!(starter.engine_version, env!("CARGO_PKG_VERSION"));

        let directory = std::env::temp_dir().join("gf_project_round_trip");
        std::fs::create_dir_all(&directory).expect("the directory is made");
        let path = directory.join("project.ron");
        write_project(&starter, &path).expect("the project is written");
        let bytes = std::fs::read(&path).expect("the file is read back");
        let read = read_project(&bytes, &path, true).expect("the project is read");
        assert_eq!(read, starter);
        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn a_starter_project_is_of_this_engine() {
        let starter = ProjectFile::starter("my_game");
        assert!(!starter.is_of_another_engine());
    }

    #[test]
    fn the_project_loader_reads_the_file_of_the_server() {
        // The loader is what lets a game load its own project through the
        // asset server, with the hot reload of the other data files.
        use crate::loader::LoaderRegistry;

        let mut registry = LoaderRegistry::new();
        registry.add(Box::new(ProjectLoader));
        let value = registry
            .load(
                PROJECT.as_bytes(),
                Path::new("project.ron"),
                &Nothing,
                std::any::TypeId::of::<ProjectFile>(),
            )
            .expect("the project is read through the loader");
        let project = value.downcast_ref::<ProjectFile>().expect("a project");
        assert_eq!(project.name, "ruins_outpost");
    }

    /// A source with nothing to read.
    struct Nothing;

    impl FileSource for Nothing {
        fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
            Err(AssetError::Io {
                path: path.to_path_buf(),
                message: "nothing here".to_owned(),
            })
        }
    }
}
