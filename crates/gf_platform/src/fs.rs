//! Filesystem access.

use std::path::{Path, PathBuf};

use crate::dirs::UserDirs;

/// Where user-writable data belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UserDirKind {
    /// Saved games.
    Saves,
    /// Configuration.
    Config,
    /// Log files.
    Logs,
    /// Regenerable cache.
    Cache,
}

/// Filesystem access, behind a trait so it can be stood in for.
pub trait PlatformFs {
    /// Reads a whole file.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read.
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>>;

    /// Whether a path exists.
    fn exists(&self, path: &Path) -> bool;

    /// The directory for a kind of user data.
    fn user_dir(&self, kind: UserDirKind) -> Option<PathBuf>;

    /// Writes a file into a user directory, creating parent directories.
    ///
    /// # Errors
    ///
    /// Returns an error if the directory does not exist or the file cannot be
    /// written.
    fn write_user(&self, kind: UserDirKind, name: &str, data: &[u8]) -> std::io::Result<PathBuf>;
}

/// The real filesystem.
#[derive(Clone, Debug, Default)]
pub struct NativeFs {
    dirs: Option<UserDirs>,
}

impl NativeFs {
    /// Creates filesystem access for an application name.
    #[must_use]
    pub fn new(app_name: &str) -> Self {
        Self {
            dirs: UserDirs::new(app_name),
        }
    }
}

impl PlatformFs for NativeFs {
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn user_dir(&self, kind: UserDirKind) -> Option<PathBuf> {
        self.dirs.as_ref().and_then(|dirs| dirs.dir(kind))
    }

    fn write_user(&self, kind: UserDirKind, name: &str, data: &[u8]) -> std::io::Result<PathBuf> {
        let dir = self.user_dir(kind).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no user directory available on this platform",
            )
        })?;
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(name);
        std::fs::write(&path, data)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_files_are_reported_not_panicked() {
        let fs = NativeFs::new("GlyphforgeTest");
        let missing = Path::new("/definitely/not/here/at/all");
        assert!(!fs.exists(missing));
        assert!(fs.read(missing).is_err());
    }

    #[test]
    fn user_directories_are_where_the_platform_expects() {
        let fs = NativeFs::new("GlyphforgeTest");
        let saves = fs.user_dir(UserDirKind::Saves).expect("a saves directory");
        assert!(saves.is_absolute(), "{saves:?}");
    }
}
