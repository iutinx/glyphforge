//! The user's own settings (docs/architecture.md 12.4).
//!
//! The precedence of the configuration, low to high: the engine's
//! defaults, the project's own file, the **user's config file**, the
//! command-line flags. This module owns the user layer: a versioned RON
//! file of [`GraphicsSettings`] in the user's config directory, read at
//! startup and written whenever the player changes something.
//!
//! Fail-soft, like every asset path (docs/architecture.md 4.1.6): a file
//! that cannot be read, or one whose version the engine does not know,
//! is a warning and the defaults. The game never fails to start over its
//! own settings.

use std::path::Path;

use gf_assets::{FileSource, read_versioned};
use gf_platform::fs::{PlatformFs, UserDirKind};
use gf_world::settings::{GraphicsSettings, GraphicsSettingsLoader};

/// The name of the user's settings file, inside the config directory.
pub const USER_SETTINGS_FILE: &str = "settings.gfx.ron";

/// How many entries of a log tail to keep; a crash log holds them.
pub const CRASH_LOG_TAIL: usize = 200;

/// Reads the user's settings file, when there is one.
///
/// `None` when the config directory or the file is not there — the
/// ordinary first run. A file that cannot be parsed, or whose version
/// the engine does not know, is one warning and `None`: the layer
/// falls through to the project's file or the defaults.
#[must_use]
pub fn read_user_settings(fs: &dyn PlatformFs) -> Option<GraphicsSettings> {
    let dir = fs.user_dir(UserDirKind::Config)?;
    let path = dir.join(USER_SETTINGS_FILE);
    let Ok(bytes) = fs.read(&path) else {
        // No file yet is the ordinary first run, not a warning.
        return None;
    };
    match read_versioned(
        &bytes,
        &path,
        GraphicsSettingsLoader::migrations(),
        false,
        &[],
    ) {
        Ok(settings) => Some(settings),
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "user settings unreadable; falling through");
            None
        }
    }
}

/// Reads the user's settings, or falls back to the engine's defaults.
#[must_use]
pub fn load_user_settings(fs: &dyn PlatformFs) -> GraphicsSettings {
    read_user_settings(fs).unwrap_or_default()
}

/// Writes the user's settings into the config directory.
///
/// # Errors
///
/// Returns the write error, so a caller that cares (the settings screen
/// saves on every change and only logs) can say so once, not every frame.
pub fn save_user_settings(
    fs: &dyn PlatformFs,
    settings: &GraphicsSettings,
) -> std::io::Result<std::path::PathBuf> {
    let ron = ron::ser::to_string_pretty(settings, ron::ser::PrettyConfig::default())
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    fs.write_user(UserDirKind::Config, USER_SETTINGS_FILE, ron.as_bytes())
}

/// Reads a settings file from an arbitrary path, for the
/// `--gfx-settings` command-line flag (docs/architecture.md 12.3).
///
/// # Errors
///
/// Returns an error when the file cannot be read or its version is not
/// one the engine knows.
pub fn read_settings_file(
    path: &Path,
    roots: Vec<std::path::PathBuf>,
) -> Result<GraphicsSettings, gf_assets::AssetError> {
    let source = gf_assets::DiskRootsFileSource::new(roots, false);
    let bytes = source.read(path)?;
    read_versioned(
        &bytes,
        path,
        GraphicsSettingsLoader::migrations(),
        source.is_strict(),
        &[],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::path::PathBuf;

    /// A filesystem stand-in over one real directory, so the tests touch
    /// nothing the user owns.
    struct TempFs {
        root: PathBuf,
    }

    impl TempFs {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("gf_user_config_{name}"));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("temp dir");
            Self { root }
        }
    }

    impl PlatformFs for TempFs {
        fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
            std::fs::read(path)
        }

        fn exists(&self, path: &Path) -> bool {
            path.exists()
        }

        fn user_dir(&self, _kind: UserDirKind) -> Option<PathBuf> {
            Some(self.root.clone())
        }

        fn write_user(&self, _kind: UserDirKind, name: &str, data: &[u8]) -> io::Result<PathBuf> {
            let path = self.root.join(name);
            std::fs::write(&path, data)?;
            Ok(path)
        }
    }

    impl Drop for TempFs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn the_first_run_has_the_defaults_and_no_warning() {
        let fs = TempFs::new("first_run");
        assert_eq!(load_user_settings(&fs), GraphicsSettings::default());
        assert_eq!(read_user_settings(&fs), None, "no file is no layer");
    }

    #[test]
    fn saved_settings_survive_the_round_trip() {
        let fs = TempFs::new("round_trip");
        let settings = GraphicsSettings {
            glow_strength: 1.25,
            crt: true,
            reduce_motion: true,
            vsync: gf_world::settings::VsyncMode::Immediate,
            ..GraphicsSettings::default()
        };
        save_user_settings(&fs, &settings).expect("the settings are written");
        assert_eq!(load_user_settings(&fs), settings);
    }

    #[test]
    fn a_damaged_settings_file_falls_back_to_the_defaults() {
        let fs = TempFs::new("damaged");
        std::fs::write(fs.root.join(USER_SETTINGS_FILE), "( not a settings file")
            .expect("junk written");
        assert_eq!(load_user_settings(&fs), GraphicsSettings::default());
    }
}
