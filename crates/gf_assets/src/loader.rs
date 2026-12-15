//! The loaders: what turns the bytes of a file into an asset.
//!
//! The server knows nothing about the kinds of asset there are. A loader is
//! registered for an extension, and it reads the file into a value of the
//! kind it makes (docs/architecture.md 4.2, 11.2).

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::error::AssetError;

/// An asset: a value the server keeps and hands out.
pub trait Asset: Any {}

impl<T: Any> Asset for T {}

/// A way for a loader to read the files that go with the one it loads.
///
/// An asset can be more than one file: the atlas is a description, an image
/// and a blob of descriptors. The loader reads the others through this, so
/// that the server is the one that knows the files.
pub trait FileSource {
    /// Reads a file, in bytes.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read.
    fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError>;

    /// Whether a field the engine does not know is an error.
    ///
    /// The loader of a file with a version asks the source, so that the
    /// strictness is the one setting of the server.
    fn is_strict(&self) -> bool {
        false
    }
}

/// [`FileSource`] that searches an ordered list of disk root directories.
///
/// Earlier roots take precedence over later ones (e.g. game `assets/` before
/// shared engine `assets/`). Absolute paths are read directly.
#[derive(Clone, Debug, Default)]
pub struct DiskRootsFileSource {
    roots: Vec<PathBuf>,
    strict: bool,
}

impl DiskRootsFileSource {
    /// Creates a disk-roots source with `roots` searched in order.
    #[must_use]
    pub fn new(roots: Vec<PathBuf>, strict: bool) -> Self {
        Self { roots, strict }
    }

    /// Returns the configured search roots.
    #[must_use]
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }
}

impl FileSource for DiskRootsFileSource {
    fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
        if path.is_absolute() || self.roots.is_empty() {
            return std::fs::read(path).map_err(|error| AssetError::Io {
                path: path.to_path_buf(),
                message: error.to_string(),
            });
        }
        for root in &self.roots {
            let candidate = root.join(path);
            if candidate.is_file() {
                return std::fs::read(&candidate).map_err(|error| AssetError::Io {
                    path: candidate,
                    message: error.to_string(),
                });
            }
        }
        // Fallback: try direct relative path before failing.
        if path.is_file() {
            return std::fs::read(path).map_err(|error| AssetError::Io {
                path: path.to_path_buf(),
                message: error.to_string(),
            });
        }
        Err(AssetError::Io {
            path: path.to_path_buf(),
            message: "not found in any configured asset root".to_string(),
        })
    }

    fn is_strict(&self) -> bool {
        self.strict
    }
}

/// [`FileSource`] that delegates to an ordered list of inner [`FileSource`]s.
#[derive(Default)]
pub struct CompositeFileSource {
    sources: Vec<Box<dyn FileSource>>,
    strict: bool,
}

impl CompositeFileSource {
    /// Creates a composite file source from `sources` in priority order.
    #[must_use]
    pub fn new(sources: Vec<Box<dyn FileSource>>, strict: bool) -> Self {
        Self { sources, strict }
    }
}

impl FileSource for CompositeFileSource {
    fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
        let mut last_err = None;
        for src in &self.sources {
            match src.read(path) {
                Ok(bytes) => return Ok(bytes),
                Err(err) => last_err = Some(err),
            }
        }
        Err(last_err.unwrap_or_else(|| AssetError::Io {
            path: path.to_path_buf(),
            message: "no file sources configured".to_string(),
        }))
    }

    fn is_strict(&self) -> bool {
        self.strict
    }
}

/// What turns the bytes of a file into an asset.
pub trait AssetLoader: Send + Sync {
    /// The extension of the files this loader reads, without the dot.
    fn extension(&self) -> &'static str;

    /// Reads the asset out of the bytes of a file.
    ///
    /// # Errors
    ///
    /// Returns an error when the bytes are not what the loader expects.
    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError>;
}

/// The loaders of the server, by the extension of the files they read.
///
/// More than one loader can read the same extension: the server asks each
/// in the order they were added, and the first one that reads the file
/// **as the kind of asset that was asked for** wins (docs/architecture.md
/// 11.3).
#[derive(Default)]
pub struct LoaderRegistry {
    /// The loaders, by extension.
    loaders: BTreeMap<String, Vec<Box<dyn AssetLoader>>>,
}

impl LoaderRegistry {
    /// A registry with no loaders.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a loader.
    pub fn add(&mut self, loader: Box<dyn AssetLoader>) {
        let extension = loader.extension().to_ascii_lowercase();
        self.loaders.entry(extension).or_default().push(loader);
    }

    /// How many loaders there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.loaders.values().map(Vec::len).sum()
    }

    /// Whether there are no loaders.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reads a file with the loader of its extension, and with the loader
    /// whose asset is of the kind asked for.
    ///
    /// A loader that reads the file as another kind is not a failure: a
    /// format whose fields are all optional can parse anything, and the
    /// file may belong to a loader later in the list. The search goes on
    /// past it, and the first loader of the wanted kind wins.
    ///
    /// # Errors
    ///
    /// Returns an error when no loader reads the extension of the file,
    /// when every loader of that extension refuses the file, or when some
    /// loader reads it as another kind and none reads it as the wanted
    /// one.
    pub fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
        kind: TypeId,
    ) -> Result<Box<dyn Any>, AssetError> {
        let extension = extension_of(path);
        let Some(loaders) = self.loaders.get(&extension) else {
            return Err(AssetError::NoLoader {
                path: path.to_path_buf(),
            });
        };

        let mut first_error = None;
        let mut wrong_kind = false;
        for loader in loaders {
            match loader.load(bytes, path, files) {
                Ok(value) => {
                    if (*value).type_id() == kind {
                        return Ok(value);
                    }
                    // The loader read the file, but as another kind.
                    wrong_kind = true;
                }
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }

        if wrong_kind {
            return Err(AssetError::WrongKind {
                path: path.to_path_buf(),
            });
        }
        Err(first_error.unwrap_or_else(|| AssetError::NoLoader {
            path: path.to_path_buf(),
        }))
    }
}

/// The extension of a path, in lower case and without the dot.
fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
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

    /// A loader whose format has every field optional, so it reads any
    /// file of its extension into a `u64` — the shape of the bug that made
    /// the theme loader swallow the scene file.
    struct Anything;

    impl AssetLoader for Anything {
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

    /// A loader that refuses every file.
    struct Refuses;

    impl AssetLoader for Refuses {
        fn extension(&self) -> &'static str {
            "num"
        }

        fn load(
            &self,
            _bytes: &[u8],
            path: &Path,
            _files: &dyn FileSource,
        ) -> Result<Box<dyn Any>, AssetError> {
            Err(AssetError::Parse {
                path: path.to_path_buf(),
                message: "not this one".to_owned(),
            })
        }
    }

    /// A source that has nothing.
    struct Nothing;

    impl FileSource for Nothing {
        fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
            Err(AssetError::Io {
                path: path.to_path_buf(),
                message: "nothing here".to_owned(),
            })
        }
    }

    #[test]
    fn a_loader_reads_the_file_of_its_extension() {
        let mut registry = LoaderRegistry::new();
        registry.add(Box::new(Numbers));

        let value = registry
            .load(
                b"42",
                Path::new("numbers.num"),
                &Nothing,
                TypeId::of::<u32>(),
            )
            .expect("the file is read");
        assert_eq!(value.downcast_ref::<u32>(), Some(&42));
    }

    #[test]
    fn the_extension_is_looked_at_in_any_case() {
        let mut registry = LoaderRegistry::new();
        registry.add(Box::new(Numbers));

        assert!(
            registry
                .load(
                    b"42",
                    Path::new("numbers.NUM"),
                    &Nothing,
                    TypeId::of::<u32>()
                )
                .is_ok()
        );
    }

    #[test]
    fn a_file_of_an_unknown_extension_is_an_error() {
        let registry = LoaderRegistry::new();
        let error = registry
            .load(
                b"42",
                Path::new("numbers.num"),
                &Nothing,
                TypeId::of::<u32>(),
            )
            .expect_err("there is no loader");
        assert!(matches!(error, AssetError::NoLoader { .. }));
    }

    #[test]
    fn the_next_loader_is_tried_when_one_refuses() {
        let mut registry = LoaderRegistry::new();
        registry.add(Box::new(Refuses));
        registry.add(Box::new(Numbers));

        let value = registry
            .load(
                b"42",
                Path::new("numbers.num"),
                &Nothing,
                TypeId::of::<u32>(),
            )
            .expect("the second loader reads it");
        assert_eq!(value.downcast_ref::<u32>(), Some(&42));
    }

    #[test]
    fn the_error_of_the_first_loader_is_the_one_that_is_kept() {
        let mut registry = LoaderRegistry::new();
        registry.add(Box::new(Refuses));
        registry.add(Box::new(Refuses));

        let error = registry
            .load(
                b"42",
                Path::new("numbers.num"),
                &Nothing,
                TypeId::of::<u32>(),
            )
            .expect_err("both refuse");
        assert!(error.to_string().contains("not this one"));
    }

    #[test]
    fn a_loader_that_reads_the_file_as_another_kind_does_not_win() {
        // The forgiving loader (every field optional) is registered
        // first, as the theme loader is in the slice; asking for a `u32`
        // must skip it and reach the loader that makes one.
        let mut registry = LoaderRegistry::new();
        registry.add(Box::new(Anything));
        registry.add(Box::new(Numbers));

        let value = registry
            .load(
                b"42",
                Path::new("numbers.num"),
                &Nothing,
                TypeId::of::<u32>(),
            )
            .expect("the second loader makes the wanted kind");
        assert_eq!(value.downcast_ref::<u32>(), Some(&42));

        // Asking for the kind the forgiving loader makes gets it.
        let value = registry
            .load(
                b"42",
                Path::new("numbers.num"),
                &Nothing,
                TypeId::of::<u64>(),
            )
            .expect("the first loader makes this kind");
        assert_eq!(value.downcast_ref::<u64>(), Some(&42));
    }

    #[test]
    fn nothing_of_the_wanted_kind_is_a_wrong_kind_error() {
        let mut registry = LoaderRegistry::new();
        registry.add(Box::new(Anything));

        let error = registry
            .load(
                b"42",
                Path::new("numbers.num"),
                &Nothing,
                TypeId::of::<u32>(),
            )
            .expect_err("the only loader makes another kind");
        assert!(matches!(error, AssetError::WrongKind { .. }));
    }

    #[test]
    fn the_registry_counts_its_loaders() {
        let mut registry = LoaderRegistry::new();
        assert!(registry.is_empty());

        registry.add(Box::new(Numbers));
        registry.add(Box::new(Refuses));
        assert_eq!(registry.len(), 2);
    }
}
