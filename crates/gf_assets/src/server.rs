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

use crate::archive::{ArchiveFileSource, ArchiveReader};
use crate::error::AssetError;
use crate::handle::{Handle, HandleState};
use crate::loader::{Asset, AssetLoader, DiskRootsFileSource, FileSource, LoaderRegistry};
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
    /// The loaded files, by the kind of asset they are and their path: a
    /// file can be read as two kinds, and both sources stay.
    sources: BTreeMap<(TypeId, PathBuf), Source>,
    /// The events, waiting to be read.
    events: VecDeque<AssetEvent>,
    /// The watcher of the files, when the server watches any.
    watcher: Option<Watcher>,
    /// Whether a field the engine does not know is an error.
    strict: bool,
    /// Optional custom file source (e.g. packed `.gfpack` archive or ordered dev roots).
    file_source: Option<Box<dyn FileSource>>,
    /// True when backed by a packed archive (hot reload disabled).
    packed: bool,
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
            file_source: None,
            packed: false,
        }
    }

    /// Returns standard candidate paths for `assets.gfpack` in release bundles.
    ///
    /// Order: `explicit` (if `Some`), `<exe_dir>/assets.gfpack` (Windows portable),
    /// and `<exe_dir>/../Resources/assets.gfpack` (macOS `.app` bundle).
    #[must_use]
    pub fn default_archive_candidates(explicit: Option<&Path>) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if let Some(path) = explicit {
            out.push(path.to_path_buf());
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(exe_dir) = exe.parent()
        {
            out.push(exe_dir.join("assets.gfpack"));
            out.push(exe_dir.join("..").join("Resources").join("assets.gfpack"));
        }
        out
    }

    /// Creates an [`AssetServer`] backed by the first readable `assets.gfpack` in
    /// `archive_candidates`, or by loose `dev_roots` with hot-reload watching when
    /// no packed archive is present.
    #[must_use]
    pub fn from_bundle_or_dirs(archive_candidates: &[PathBuf], dev_roots: &[PathBuf]) -> Self {
        let mut server = Self::new();
        for candidate in archive_candidates {
            if candidate.is_file() {
                match std::fs::File::open(candidate)
                    .map_err(|e| AssetError::Io {
                        path: candidate.clone(),
                        message: e.to_string(),
                    })
                    .and_then(ArchiveReader::open)
                {
                    Ok(reader) => {
                        tracing::info!(archive = %candidate.display(), "using packed asset archive");
                        server.file_source =
                            Some(Box::new(ArchiveFileSource::new(Arc::new(reader), false)));
                        server.packed = true;
                        return server;
                    }
                    Err(error) => {
                        tracing::warn!(
                            archive = %candidate.display(),
                            %error,
                            "failed to open packed archive; trying next source"
                        );
                    }
                }
            }
        }

        server.file_source = Some(Box::new(DiskRootsFileSource::new(
            dev_roots.to_vec(),
            false,
        )));
        for root in dev_roots {
            if root.is_dir()
                && let Err(error) = server.watch(root)
            {
                tracing::warn!(root = %root.display(), %error, "could not watch asset root");
            }
        }
        server
    }

    /// Configures a custom [`FileSource`] on this server.
    #[must_use]
    pub fn with_file_source(mut self, source: Box<dyn FileSource>) -> Self {
        self.file_source = Some(source);
        self
    }

    /// Returns `true` when this server is reading from a packed `.gfpack` archive.
    #[must_use]
    pub const fn is_packed(&self) -> bool {
        self.packed
    }

    /// Reads raw bytes for `path` through the server's active [`FileSource`].
    ///
    /// # Errors
    ///
    /// Returns [`AssetError`] if the file cannot be read.
    pub fn read_raw_bytes(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
        FileSource::read(self, path)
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
            .get(&(kind, path.to_path_buf()))
            .map(|source| (source.id, Arc::clone(&source.state)));
        let (id, state, was_known) = if let Some((id, state)) = known {
            (id, state, true)
        } else {
            // The id of a file is the id of its path: the same file has
            // the same id in two runs, in the packed archive and on every
            // machine (docs/architecture.md 11.1).
            let id = AssetId::from_path(&path.to_string_lossy());
            let state = Arc::new(HandleState::new(id));
            (state.id(), state, false)
        };
        let handle = Handle::from_state(Arc::clone(&state));

        match self.read(path, kind) {
            Ok(value) => {
                self.stores.entry(kind).or_default().insert(id, value);
                self.sources.insert(
                    (kind, path.to_path_buf()),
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
        // The source is found by the kind as well as by the id: the same
        // file can be read as two kinds, and removing one leaves the
        // other alone.
        let key = self
            .sources
            .iter()
            .find(|(_, source)| source.kind == kind && source.id == handle.id())
            .map(|(key, _)| key.clone());
        if let Some(key) = key
            && let Some(source) = self.sources.remove(&key)
        {
            source.state.kill();
            self.events.push_back(AssetEvent::Removed {
                id: handle.id(),
                path: source.path,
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
            // files of the directory belong to which asset. Also match
            // relative source keys whose suffix matches the changed file's
            // directory (for DiskRootsFileSource).
            let files: Vec<PathBuf> = self
                .sources
                .keys()
                .map(|(_, file)| file)
                .filter(|file| {
                    if file.parent() == Some(directory) {
                        return true;
                    }
                    if let Some(file_parent) = file.parent()
                        && !file_parent.as_os_str().is_empty()
                    {
                        return directory.ends_with(file_parent);
                    }
                    path.ends_with(file)
                })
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
        let bytes = FileSource::read(self, path)?;
        let source: &dyn FileSource = self;
        self.loaders.load(&bytes, path, source, kind)
    }

    /// Loads the asset of a file again.
    ///
    /// A file can be the source of more than one kind of asset (the
    /// loader dispatch of docs/architecture.md 11.3 reads it as each in
    /// turn), so every kind of it is loaded again.
    fn reload(&mut self, path: &Path) {
        let sources: Vec<(TypeId, AssetId)> = self
            .sources
            .values()
            .filter(|source| source.path == *path)
            .map(|source| (source.kind, source.id))
            .collect();
        if sources.is_empty() {
            return;
        }

        for (kind, id) in sources {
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
}

impl FileSource for AssetServer {
    fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
        if let Some(source) = &self.file_source {
            return source.read(path);
        }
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

    /// A loader that reads the same file as a larger whole number, so that
    /// a file can be the source of two kinds of asset.
    struct Numbers64;

    impl AssetLoader for Numbers64 {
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
            let number: u64 = text
                .trim()
                .parse::<u64>()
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
    fn the_id_of_a_file_is_the_id_of_its_path() {
        // Two servers, and so two runs: the same file has the same id,
        // which is what makes a reference to it in a data file stable
        // (docs/architecture.md 11.1).
        let directory = test_directory("the_id_of_a_file_is_the_id_of_its_path");
        let path = directory.join("number.num");
        std::fs::write(&path, "42").expect("the file is written");

        let mut one = AssetServer::new();
        one.add_loader(Box::new(Numbers));
        let mut other = AssetServer::new();
        other.add_loader(Box::new(Numbers));

        let handle = one.load::<u32>(&path);
        let again = other.load::<u32>(&path);
        assert_eq!(handle.id(), again.id());
        assert_eq!(handle.id(), AssetId::from_path(&path.to_string_lossy()));

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_file_read_as_two_kinds_keeps_both_of_them() {
        // The loader dispatch reads a file as each kind in turn, so one
        // file can be the source of two assets. Both sources stay, and
        // taking one kind away leaves the other (docs/architecture.md 11.3).
        let directory = test_directory("a_file_read_as_two_kinds_keeps_both_of_them");
        let path = directory.join("number.num");
        std::fs::write(&path, "42").expect("the file is written");

        let mut server = AssetServer::new();
        server.add_loader(Box::new(Numbers));
        server.add_loader(Box::new(Numbers64));

        let small = server.load::<u32>(&path);
        let big = server.load::<u64>(&path);
        assert_eq!(server.get(&small), Some(&42));
        assert_eq!(server.get(&big), Some(&42));
        // One file, one id: the kind is what tells the two assets apart.
        assert_eq!(small.id(), big.id());

        assert!(server.remove(&small));
        assert!(!server.contains(&small));
        assert!(
            server.contains(&big),
            "the other kind of the file is still there"
        );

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

    #[test]
    fn from_bundle_or_dirs_loads_identically_from_dev_roots_and_pack() {
        use crate::archive::ArchiveWriter;

        let directory = test_directory("bundle_or_dirs");
        let game_root = directory.join("game_assets");
        let shared_root = directory.join("shared_assets");
        std::fs::create_dir_all(game_root.join("sub")).expect("mkdir game");
        std::fs::create_dir_all(shared_root.join("sub")).expect("mkdir shared");

        // Game root overrides shared root on collision.
        std::fs::write(shared_root.join("sub/a.num"), "10").expect("write shared a");
        std::fs::write(game_root.join("sub/a.num"), "42").expect("write game a");
        std::fs::write(shared_root.join("sub/b.num"), "99").expect("write shared b");

        // 1. Loose dev roots mode.
        let mut dev_server =
            AssetServer::from_bundle_or_dirs(&[], &[game_root.clone(), shared_root.clone()]);
        assert!(!dev_server.is_packed());
        dev_server.add_loader(Box::new(Numbers));
        let ha = dev_server.load::<u32>(Path::new("sub/a.num"));
        let hb = dev_server.load::<u32>(Path::new("sub/b.num"));
        assert_eq!(dev_server.get(&ha), Some(&42));
        assert_eq!(dev_server.get(&hb), Some(&99));
        assert_eq!(
            dev_server
                .read_raw_bytes(Path::new("sub/a.num"))
                .expect("raw bytes"),
            b"42"
        );

        // 2. Packed archive mode.
        let pack_path = directory.join("assets.gfpack");
        let mut writer = ArchiveWriter::new();
        writer.add_blob("sub/a.num", "num", 1, b"42".to_vec());
        writer.add_blob("sub/b.num", "num", 1, b"99".to_vec());
        let file = std::fs::File::create(&pack_path).expect("create pack");
        writer.write_to(file).expect("write pack");

        let mut pack_server = AssetServer::from_bundle_or_dirs(&[pack_path], &[]);
        assert!(pack_server.is_packed());
        pack_server.add_loader(Box::new(Numbers));
        let pha = pack_server.load::<u32>(Path::new("sub/a.num"));
        let phb = pack_server.load::<u32>(Path::new("sub/b.num"));
        assert_eq!(pack_server.get(&pha), Some(&42));
        assert_eq!(pack_server.get(&phb), Some(&99));

        let _ = std::fs::remove_dir_all(&directory);
    }
}
