//! Asset server, handles, loaders, hot reload, versioned formats.
//!
//! Layer L1 (docs/architecture.md section 4.3).
//!
//! Owns: the asset server, handles, the loader registry, dependency
//! tracking, hot reload, the versioned format migration framework, and the
//! packed archive reader.
//!
//! Exposes: [`AssetLoader`], [`Assets`], [`Handle`], and the asset events
//! (loaded, modified, removed, failed).
//!
//! Must not: know about specific asset types; other crates register
//! loaders. Depends on `gf_core` only.
//!
//! # The shape of the layer
//!
//! - [`AssetServer`] finds the files, reads them with the loaders, keeps
//!   what it read, and watches the files so that a change is noticed while
//!   the game runs.
//! - [`Handle`] is what a piece of code holds of an asset. It is the id of
//!   the asset, not the path of the file, so that renaming a file does not
//!   break it.
//! - [`AssetLoader`] is what turns the bytes of a file into an asset. The
//!   server knows nothing about the kinds of asset there are; other crates
//!   register the loaders.
//! - [`read_versioned`] reads a file whose format carries its version: the
//!   version first, the migration chain, then the data.
//!
//! The layer fails soft. An asset that cannot be read is an event and a
//! logged error, and the handle of it points at nothing, so the caller
//! draws its placeholder instead of the game crashing.

pub mod archive;
pub mod error;
pub mod handle;
pub mod loader;
pub mod project;
pub mod server;
pub mod version;
pub mod watcher;

pub use archive::{
    ARCHIVE_FORMAT_VERSION, ArchiveEntry, ArchiveFileSource, ArchiveReader, ArchiveToc,
    ArchiveWriter, fnv1a_64,
};

pub use error::AssetError;
pub use handle::{Handle, WeakHandle};
pub use loader::{
    Asset, AssetLoader, CompositeFileSource, DiskRootsFileSource, FileSource, LoaderRegistry,
};
pub use project::{
    LayerConfig, PROJECT_FILE_VERSION, PROJECT_MIGRATIONS, PlatformConfig, ProjectFile,
    ProjectLoader, read_project, write_project,
};
pub use server::{AssetEvent, AssetServer, Assets};
pub use version::{Migration, Versioned, read_versioned};
pub use watcher::Watcher;

pub use gf_core::ids::AssetId;
