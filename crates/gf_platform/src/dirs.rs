//! User directories.
//!
//! Resolved through the `directories` crate, which follows platform
//! convention: `~/Library/Application Support/<app>` on macOS,
//! `%APPDATA%\<app>` on Windows, and the XDG directories on Linux
//! (docs/architecture.md 12.3). Nothing is ever written next to the
//! executable.

use std::path::PathBuf;

use directories::ProjectDirs;

use crate::fs::UserDirKind;

/// The directories a user can write to.
#[derive(Clone, Debug)]
pub struct UserDirs {
    project: ProjectDirs,
}

impl UserDirs {
    /// Resolves the directories for an application name.
    ///
    /// Returns `None` when the platform has no usable home directory.
    #[must_use]
    pub fn new(app_name: &str) -> Option<Self> {
        ProjectDirs::from("", "", app_name).map(|project| Self { project })
    }

    /// The directory for a kind of user data.
    ///
    /// The `directories` crate resolves these per platform; logs get their own
    /// subdirectory so they do not mix with saves.
    #[must_use]
    pub fn dir(&self, kind: UserDirKind) -> Option<PathBuf> {
        Some(match kind {
            UserDirKind::Saves => PathBuf::from(self.project.data_dir()),
            UserDirKind::Config => PathBuf::from(self.project.config_dir()),
            UserDirKind::Logs => PathBuf::from(self.project.data_dir()).join("logs"),
            UserDirKind::Cache => PathBuf::from(self.project.cache_dir()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directories_follow_platform_convention() {
        let dirs = UserDirs::new("GlyphforgeTest").expect("a home directory");
        let saves = dirs.dir(UserDirKind::Saves).expect("a saves directory");
        let config = dirs.dir(UserDirKind::Config).expect("a config directory");
        let cache = dirs.dir(UserDirKind::Cache).expect("a cache directory");

        #[cfg(target_os = "macos")]
        {
            assert!(
                saves
                    .to_string_lossy()
                    .contains("Library/Application Support")
            );
            assert!(cache.to_string_lossy().contains("Library/Caches"));
        }
        #[cfg(target_os = "windows")]
        {
            assert!(saves.to_string_lossy().contains("AppData"));
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            assert!(
                saves.to_string_lossy().contains(".local/share")
                    || saves.to_string_lossy().contains(".config")
            );
        }

        assert!(config.is_absolute());
        assert!(cache.is_absolute());
    }

    #[test]
    fn logs_live_in_their_own_subdirectory() {
        let dirs = UserDirs::new("GlyphforgeTest").expect("a home directory");
        let logs = dirs.dir(UserDirKind::Logs).expect("a logs directory");
        assert!(logs.ends_with("logs"), "{logs:?}");
    }
}
