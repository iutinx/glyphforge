//! The asset server: what finds the files, loads them and watches them.
//!
//! The server is the one place that knows where the files are. It reads
//! them through the loaders that other crates register, keeps what it read,
//! and watches the files so that a change is noticed while the game runs
//! (docs/architecture.md 11.1, 11.6).
//!
//! The server fails soft: an asset that cannot be read is an event and a
//! logged error, and the handle of it points at nothing. The caller draws
//! its placeholder.

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, VecDeque};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gf_core::ids::AssetId;

use crate::error::AssetError;
use crate::handle::{Handle, HandleState};
use crate::loader::{Asset, AssetLoader, FileSource, LoaderRegistry};
use crate::watcher::Watcher;

/// What happened to an asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetEvent {
    /// An asset was loaded.
    Loaded {
        /// The id of the asset.
        id: AssetId,
        /// The file it came from.
        path: PathBuf,
    },
    /// An asset was loaded again, because its file changed.
    Modified {
        /// The id of the asset.
        id: AssetId,
        /// The file it came from.
        path: PathBuf,
    },
    /// An asset is gone.
    Removed {
        /// The id of the asset.
        id: AssetId,
        /// The file it came from.
        path: PathBuf,
    },
    /// An asset could not be loaded.
    Failed {
        /// The file that could not be loaded.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
}

/// Where an asset came from.
struct Source {
    /// The id of the asset.
    id: AssetId,
    /// The kind of the asset.
    kind: TypeId,
    /// The file it came from.
    path: PathBuf,
    /// The state of the handle, so that it can be killed when the asset goes.
    state: Arc<HandleState>,
}

/// The assets of one kind.
///
/// The assets are held by the server; this is a view of the ones of a kind.
pub struct Assets<'a, T> {
    /// The assets, by id, when there are any of that kind.
    values: Option<&'a BTreeMap<AssetId, Box<dyn Any>>>,
    /// The kind of the assets.
    marker: PhantomData<fn() -> T>,
}

impl<T: 'static> Assets<'_, T> {
    /// The asset of an id.
    #[must_use]
    pub fn get(&self, id: AssetId) -> Option<&T> {
        self.values?
            .get(&id)
            .and_then(|value| value.downcast_ref::<T>())
    }

    /// The ids of the assets, in order.
    pub fn ids(&self) -> impl Iterator<Item = AssetId> + '_ {
        self.values
            .into_iter()
            .flat_map(|values| values.keys().copied())
    }

    /// How many assets there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.map_or(0, BTreeMap::len)
    }

    /// Whether there are no assets.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The server of the assets.
pub struct AssetServer {
    /// The loaders, by the extension of the files they read.
    loaders: LoaderRegistry,
    /// The assets, by kind and by id.
    stores: BTreeMap<TypeId, BTreeMap<AssetId, Box<dyn Any>>>,
    /// Which asset came from which file.
    sources: BTreeMap<PathBuf, Source>,
    /// The events, waiting to be read.
    events: VecDeque<AssetEvent>,
    /// The watcher of the files, when the server watches any.
    watcher: Option<Watcher>,
    /// Whether a field the engine does not know is an error.
    strict: bool,
}

impl Default for AssetServer {
    fn default() -> Self {
        Self::new()
    }
}

impl AssetServer {
    /// A server with no loaders.
    #[must_use]
    pub fn new() -> Self {
        Self {
            loaders: LoaderRegistry::new(),
            stores: BTreeMap::new(),
            sources: BTreeMap::new(),
            events: VecDeque::new(),
            watcher: None,
            strict: false,
        }
    }

    /// A server that refuses a file with fields it does not know.
    ///
    /// This is what the continuous integration runs with, so that a file
    /// of a newer version is caught there and not in a game.
    #[must_use]
    pub fn strict(mut self) -> Self {
        self.strict = true;
        self
    }

    /// Whether the server refuses unknown fields.
    #[must_use]
    pub fn is_strict(&self) -> bool {
        self.strict
    }

    /// Adds a loader.
    pub fn add_loader(&mut self, loader: Box<dyn AssetLoader>) {
        self.loaders.add(loader);
    }

    /// Watches a directory, so that a change to a file in it is noticed.
    ///
    /// # Errors
    ///
    /// Returns an error when the directory cannot be watched.
    pub fn watch(&mut self, path: &Path) -> Result<(), AssetError> {
        if self.watcher.is_none() {
            self.watcher = Some(Watcher::new()?);
        }
        if let Some(watcher) = &mut self.watcher {
            watcher.watch(path)?;
        }
        Ok(())
    }

    /// Loads an asset from a file.
    ///
    /// The asset of a file that is already loaded keeps its id, so that the
    /// handles of it stay good. A file that cannot be read is an event and
    /// a logged error, and the handle of it points at nothing.
    pub fn load<T: Asset>(&mut self, path: &Path) -> Handle<T> {
        let kind = TypeId::of::<T>();
        let known = self
            .sources
            .get(path)
            .filter(|source| source.kind == kind)
            .map(|source| (source.id, Arc::clone(&source.state)));
        let (id, state, was_known) = if let Some((id, state)) = known {
            (id, state, true)
        } else {
            let state = Arc::new(HandleState::new(AssetId::new()));
            (state.id(), state, false)
        };
        let handle = Handle::from_state(Arc::clone(&state));

        match self.read(path, kind) {
            Ok(value) => {
                self.stores.entry(kind).or_default().insert(id, value);
                self.sources.insert(
                    path.to_path_buf(),
                    Source {
                        id,
                        kind,
                        path: path.to_path_buf(),
                        state,
                    },
                );
                let event = if was_known {
                    AssetEvent::Modified {
                        id,
                        path: path.to_path_buf(),
                    }
                } else {
                    AssetEvent::Loaded {
                        id,
                        path: path.to_path_buf(),
                    }
                };
                self.events.push_back(event);
            }
            Err(error) => {
                tracing::error!(path = %path.display(), %error, "the asset was not loaded");
                self.events.push_back(AssetEvent::Failed {
                    path: path.to_path_buf(),
                    message: error.to_string(),
                });
                if !was_known {
                    // The handle points at nothing: there is no asset.
                    state.kill();
                }
            }
        }

        handle
    }

    /// The asset of a handle.
    #[must_use]
    pub fn get<T: Asset>(&self, handle: &Handle<T>) -> Option<&T> {
        let store = self.stores.get(&TypeId::of::<T>())?;
        let value = store.get(&handle.id())?;
        value.downcast_ref::<T>()
    }

    /// Whether the server has the asset of a handle.
    #[must_use]
    pub fn contains<T: Asset>(&self, handle: &Handle<T>) -> bool {
        self.get(handle).is_some()
    }

    /// The assets of one kind.
    #[must_use]
    pub fn assets<T: Asset>(&self) -> Assets<'_, T> {
        Assets {
            values: self.stores.get(&TypeId::of::<T>()),
            marker: PhantomData,
        }
    }

    /// Takes an asset out of the server.
    ///
    /// The handles of it are told that the asset is gone.
    pub fn remove<T: Asset>(&mut self, handle: &Handle<T>) -> bool {
        let kind = TypeId::of::<T>();
        let Some(store) = self.stores.get_mut(&kind) else {
            return false;
        };
        if store.remove(&handle.id()).is_none() {
            return false;
        }
        if let Some(source) = self
            .sources
            .values()
            .find(|source| source.id == handle.id() && source.kind == kind)
        {
            source.state.kill();
            let path = source.path.clone();
            self.sources.retain(|_, source| source.id != handle.id());
            self.events.push_back(AssetEvent::Removed {
                id: handle.id(),
                path,
            });
        }
        true
    }

    /// Looks at the files that changed and loads the assets of them again.
    ///
    /// The events of the reload are in the queue, like the events of the
    /// first load.
    pub fn poll(&mut self) {
        let changed = match &self.watcher {
            Some(watcher) => watcher.poll(),
            None => Vec::new(),
        };
        if changed.is_empty() {
            return;
        }

        for path in changed {
            let Some(directory) = path.parent() else {
                continue;
            };
            // Every asset of the directory is loaded again: an asset can
            // be more than one file, and the server does not know which
            // files of the directory belong to which asset.
            let files: Vec<PathBuf> = self
                .sources
                .keys()
                .filter(|file| file.parent() == Some(directory))
                .cloned()
                .collect();
            for file in files {
                self.reload(&file);
            }
        }
    }

    /// The events since the last time they were read.
    pub fn drain_events(&mut self) -> Vec<AssetEvent> {
        self.events.drain(..).collect()
    }

    /// Reads a file with the loader of its extension.
    fn read(&self, path: &Path, kind: TypeId) -> Result<Box<dyn Any>, AssetError> {
        let bytes = std::fs::read(path).map_err(|error| AssetError::Io {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
        let source: &dyn FileSource = self;
        let value = self.loaders.load(&bytes, path, source)?;
        if (*value).type_id() != kind {
            return Err(AssetError::WrongKind {
                path: path.to_path_buf(),
            });
        }
        Ok(value)
    }

    /// Loads the asset of a file again.
    fn reload(&mut self, path: &Path) {
        let Some((id, kind)) = self
            .sources
            .get(path)
            .map(|source| (source.id, source.kind))
        else {
            return;
        };

        match self.read(path, kind) {
            Ok(value) => {
                self.stores.entry(kind).or_default().insert(id, value);
                self.events.push_back(AssetEvent::Modified {
                    id,
                    path: path.to_path_buf(),
                });
            }
            Err(error) => {
                // The asset that is there stays: a file that is being
                // written is often broken for a moment.
                tracing::error!(path = %path.display(), %error, "the asset was not loaded again");
                self.events.push_back(AssetEvent::Failed {
                    path: path.to_path_buf(),
                    message: error.to_string(),
                });
            }
        }
    }
}

impl FileSource for AssetServer {
    fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
        std::fs::read(path).map_err(|error| AssetError::Io {
            path: path.to_path_buf(),
            message: error.to_string(),
        })
    }

    fn is_strict(&self) -> bool {
        self.strict
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A loader that reads a file of whole numbers.
    struct Numbers;

    impl AssetLoader for Numbers {
        fn extension(&self) -> &'static str {
            "num"
        }

        fn load(
            &self,
            bytes: &[u8],
            path: &Path,
            _files: &dyn FileSource,
        ) -> Result<Box<dyn Any>, AssetError> {
            let text = std::str::from_utf8(bytes).map_err(|error| AssetError::Parse {
                path: path.to_path_buf(),
                message: error.to_string(),
            })?;
            let number: u32 = text
                .trim()
                .parse::<u32>()
                .map_err(|error| AssetError::Parse {
                    path: path.to_path_buf(),
                    message: error.to_string(),
                })?;
            Ok(Box::new(number))
        }
    }

    /// The directory of the files of a test.
    ///
    /// Every test has a directory of its own, so that the tests do not
    /// take the files of each other away.
    fn test_directory(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("gf_assets_server_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("the directory is made");
        directory
    }

    #[test]
    fn an_asset_is_loaded_and_handed_out() {
        let directory = test_directory("an_asset_is_loaded_and_handed_out");
        let path = directory.join("number.num");
        std::fs::write(&path, "42").expect("the file is written");

        let mut server = AssetServer::new();
        server.add_loader(Box::new(Numbers));
        let handle = server.load::<u32>(&path);

        assert_eq!(server.get(&handle), Some(&42));
        assert!(server.contains(&handle));
        assert!(handle.is_alive());

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_events_say_that_the_asset_was_loaded() {
        let directory = test_directory("the_events_say_that_the_asset_was_loaded");
        let path = directory.join("number.num");
        std::fs::write(&path, "42").expect("the file is written");

        let mut server = AssetServer::new();
        server.add_loader(Box::new(Numbers));
        let handle = server.load::<u32>(&path);

        let events = server.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(
            events.first(),
            Some(&AssetEvent::Loaded {
                id: handle.id(),
                path: path.clone()
            })
        );
        assert!(server.drain_events().is_empty(), "the events are read once");

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_file_that_is_not_there_fails_soft() {
        let directory = test_directory("a_file_that_is_not_there_fails_soft");
        let path = directory.join("missing.num");

        let mut server = AssetServer::new();
        server.add_loader(Box::new(Numbers));
        let handle = server.load::<u32>(&path);

        assert_eq!(server.get(&handle), None);
        assert!(!handle.is_alive(), "the handle points at nothing");

        let events = server.drain_events();
        assert!(matches!(events.first(), Some(AssetEvent::Failed { .. })));

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_file_of_another_kind_is_refused() {
        let directory = test_directory("a_file_of_another_kind_is_refused");
        let path = directory.join("number.num");
        std::fs::write(&path, "42").expect("the file is written");

        let mut server = AssetServer::new();
        server.add_loader(Box::new(Numbers));
        let handle = server.load::<String>(&path);

        assert_eq!(server.get(&handle), None);
        assert!(matches!(
            server.drain_events().first(),
            Some(AssetEvent::Failed { .. })
        ));

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_asset_keeps_its_id_when_it_is_loaded_again() {
        let directory = test_directory("an_asset_keeps_its_id_when_it_is_loaded_again");
        let path = directory.join("number.num");
        std::fs::write(&path, "42").expect("the file is written");

        let mut server = AssetServer::new();
        server.add_loader(Box::new(Numbers));
        let handle = server.load::<u32>(&path);
        let _ = server.drain_events();
        let again = server.load::<u32>(&path);

        assert_eq!(handle.id(), again.id());
        assert_eq!(server.get(&handle), Some(&42));

        let events = server.drain_events();
        assert!(matches!(events.first(), Some(AssetEvent::Modified { .. })));

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_assets_of_a_kind_are_held_together() {
        let directory = test_directory("the_assets_of_a_kind_are_held_together");
        let one = directory.join("one.num");
        let other = directory.join("other.num");
        std::fs::write(&one, "1").expect("the file is written");
        std::fs::write(&other, "2").expect("the file is written");

        let mut server = AssetServer::new();
        server.add_loader(Box::new(Numbers));
        server.load::<u32>(&one);
        server.load::<u32>(&other);

        let assets = server.assets::<u32>();
        assert_eq!(assets.len(), 2);
        assert!(!assets.is_empty());
        let values: Vec<u32> = assets
            .ids()
            .filter_map(|id| assets.get(id))
            .copied()
            .collect();
        // The ids of the assets are random, so the order of the assets is
        // not the order they were loaded in.
        let mut values = values;
        values.sort_unstable();
        assert_eq!(values, vec![1, 2]);

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_asset_that_is_taken_out_is_gone() {
        let directory = test_directory("an_asset_that_is_taken_out_is_gone");
        let path = directory.join("number.num");
        std::fs::write(&path, "42").expect("the file is written");

        let mut server = AssetServer::new();
        server.add_loader(Box::new(Numbers));
        let handle = server.load::<u32>(&path);

        let _ = server.drain_events();
        assert!(server.remove(&handle));
        assert_eq!(server.get(&handle), None);
        assert!(!handle.is_alive(), "the handle knows the asset is gone");
        assert!(matches!(
            server.drain_events().first(),
            Some(AssetEvent::Removed { .. })
        ));

        let _ = std::fs::remove_dir_all(&directory);
    }
}
