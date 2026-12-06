//! Math, IDs, time, errors, logging and deterministic RNG.
//!
//! Layer L0 (docs/architecture.md section 4.3).
//!
//! Owns: math types (re-exported `glam`), stable ID types (`AssetId`,
//! `SimId`), time types (`Tick`), error types, logging setup, the
//! deterministic RNG wrapper and `libm`-based deterministic math helpers.
//!
//! Exposes: `prelude`.
//!
//! Must not: depend on any other `gf_*` crate, or on GPU/window crates.
