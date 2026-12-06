//! Asset server, handles, loaders, hot reload, packed archives.
//!
//! Layer L1 (docs/architecture.md section 4.3).
//!
//! Owns: the asset server, handles, the loader registry, dependency
//! tracking, hot reload, the versioned format migration framework, and the
//! packed-archive reader.
//!
//! Exposes: `AssetLoader`, `Assets<T>`, `Handle<T>` and the asset events
//! (loaded, modified, removed, failed).
//!
//! Must not: know about specific asset types; other crates register loaders.
//! Depends on `gf_core` only.
