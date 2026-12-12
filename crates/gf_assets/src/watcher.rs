//! The watcher: the files that change, on their own thread.
//!
//! The file watching is always off the main thread (docs/architecture.md
//! 5.4), so the watcher runs on a thread of its own and the paths it finds
//! come through a channel. The server reads the channel when it polls, so
//! nothing here blocks the game.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher as NotifyWatcher};

use crate::error::AssetError;

/// A watcher of files.
///
/// The watcher watches the directories it is given, and every file in them.
pub struct Watcher {
    /// The watcher itself, which stops watching when it is dropped.
    watcher: RecommendedWatcher,
    /// The paths that changed, as the watcher's thread found them.
    receiver: Receiver<PathBuf>,
}

impl Watcher {
    /// Starts a watcher.
    ///
    /// # Errors
    ///
    /// Returns an error when the system cannot watch files at all.
    pub fn new() -> Result<Self, AssetError> {
        let (sender, receiver) = channel();
        let watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            if let Ok(event) = result
                && matches!(
                    event.kind,
                    EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
                )
            {
                for path in event.paths {
                    let _ = sender.send(path);
                }
            }
        })
        .map_err(|error| AssetError::Io {
            path: PathBuf::from("<watcher>"),
            message: error.to_string(),
        })?;

        Ok(Self { watcher, receiver })
    }

    /// Watches a path, and everything under it.
    ///
    /// # Errors
    ///
    /// Returns an error when the path cannot be watched.
    pub fn watch(&mut self, path: &Path) -> Result<(), AssetError> {
        self.watcher
            .watch(path, RecursiveMode::Recursive)
            .map_err(|error| AssetError::Io {
                path: path.to_path_buf(),
                message: error.to_string(),
            })
    }

    /// The paths that changed since the last time this was called.
    #[must_use]
    pub fn poll(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        while let Ok(path) = self.receiver.try_recv() {
            paths.push(path);
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_watcher_that_has_seen_nothing_says_so() {
        let watcher = Watcher::new().expect("the watcher starts");
        assert_eq!(watcher.poll().len(), 0);
    }

    #[test]
    fn a_watcher_notices_a_file_that_is_written() {
        let directory =
            std::env::temp_dir().join(format!("gf_assets_watcher_{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("the directory is made");

        let mut watcher = Watcher::new().expect("the watcher starts");
        watcher.watch(&directory).expect("the directory is watched");

        let path = directory.join("watched.txt");
        std::fs::write(&path, "written").expect("the file is written");

        // The watcher of the system is not in a hurry: the file is given
        // a few chances to show up.
        let mut seen = false;
        for _ in 0..50 {
            if watcher.poll().iter().any(|seen| seen == &path) {
                seen = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        let _ = std::fs::remove_dir_all(&directory);
        assert!(seen, "the watcher did not see the file");
    }
}
